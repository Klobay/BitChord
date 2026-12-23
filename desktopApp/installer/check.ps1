# Puts the real installer through its paces on a real Windows. It installs and removes BitChord for
# the current user, so it is for a build machine and not for one that has the app on it.
param(
    [Parameter(Mandatory)][string]$Setup,
    [Parameter(Mandatory)][string]$Msi,
    [Parameter(Mandatory)][string]$Pictures
)
$ErrorActionPreference = 'Stop'
$Setup = (Resolve-Path $Setup).Path
$Msi = (Resolve-Path $Msi).Path
New-Item -ItemType Directory -Force $Pictures | Out-Null
$Pictures = (Resolve-Path $Pictures).Path

$old = "$env:LOCALAPPDATA\BitChord"
$app = "$env:LOCALAPPDATA\Programs\BitChord"
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\BitChord'
$menu = "$([Environment]::GetFolderPath('Programs'))\BitChord.lnk"
$desktop = "$([Environment]::GetFolderPath('Desktop'))\BitChord.lnk"
$data = "$env:USERPROFILE\.local\share\bitchord"

if ((Test-Path $app) -or (Test-Path $old)) { throw 'BitChord is already installed here.' }

# One failure does not hide the next: a build that gets this far has taken a quarter of an hour.
$script:failed = @()
function Check($what, $holds) {
    if ($holds) { Write-Host "ok: $what"; return }
    Write-Host "FAILED: $what"
    $script:failed += $what
}

function Wait-Until($what, [scriptblock]$holds, $seconds = 30) {
    for ($i = 0; $i -lt $seconds * 4 -and -not (& $holds); $i++) { Start-Sleep -Milliseconds 250 }
    Check $what (& $holds)
}

function Run($program, $arguments) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $process = Start-Process $program $arguments -PassThru
    if (-not $process.WaitForExit(180000)) { $process.Kill(); throw "FAILED: $program did not finish" }
    Write-Host ("   {0} {1}: exit {2} in {3:n1} s" -f (Split-Path $program -Leaf), "$arguments", $process.ExitCode, $clock.Elapsed.TotalSeconds)
    $process.ExitCode
}

# Matched here and not with -Filter, where Windows takes 'BitChord.*' to mean 'BitChord' as well.
function Check-Nothing-Beside {
    $beside = Get-ChildItem "$env:LOCALAPPDATA\Programs" | Where-Object Name -match '^BitChord\.'
    Check "nothing is left beside the app $($beside.Name)" (-not $beside)
}

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Check -Name Native -MemberDefinition @'
public struct Rect { public int Left, Top, Right, Bottom; }
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
'@
function Picture($name) {
    $screen = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bitmap = [Drawing.Bitmap]::new($screen.Width, $screen.Height)
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    $graphics.CopyFromScreen($screen.Location, [Drawing.Point]::Empty, $screen.Size)
    $bitmap.Save("$Pictures\$name.png")
    $graphics.Dispose(); $bitmap.Dispose()
}

# Whether the window looks as it should: colour right up to its top edge, where a system title bar
# would be, and the white main button at its foot.
function Check-Drawn($what, $window) {
    $at = [Check.Native+Rect]::new()
    [void][Check.Native]::GetWindowRect($window, [ref]$at)
    $scale = ($at.Right - $at.Left) / 820
    $bitmap = [Drawing.Bitmap]::new($at.Right - $at.Left, $at.Bottom - $at.Top)
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    $graphics.CopyFromScreen($at.Left, $at.Top, 0, 0, $bitmap.Size)
    $top = $bitmap.GetPixel([int](200 * $scale), [int](12 * $scale))
    $button = $bitmap.GetPixel([int](90 * $scale), [int](468 * $scale))
    $graphics.Dispose(); $bitmap.Dispose()
    Write-Host "   $($at.Right - $at.Left) x $($at.Bottom - $at.Top), top $top, button $button"
    Check "$what has its colours" ($top.GetSaturation() -gt 0.3 -and $top.GetBrightness() -gt 0.05)
    Check "$what has its button" ($button.GetBrightness() -gt 0.85)
}

Write-Host '== Taking over from the MSI'
Check 'the MSI installs' ((Run 'msiexec' "/i `"$Msi`" /qn /norestart") -eq 0)
Check 'the MSI put the app where the installer looks for it' (Test-Path "$old\BitChord.exe")
New-Item -ItemType Directory -Force $data | Out-Null
Set-Content "$data\check.txt" 'mine'
Check 'the installer works' ((Run $Setup '/S') -eq 0)
Check 'the app is in place' (Test-Path "$app\BitChord.exe")
Check 'the copy from the MSI is gone' (-not (Test-Path "$old\BitChord.exe"))
Check 'Windows lists it' ((Get-ItemProperty $key).InstallLocation -eq $app)
Check 'it is in the Start menu' (Test-Path $menu)
Check 'it is on the desktop' (Test-Path $desktop)

Write-Host '== Opening'
$env:JAVA_TOOL_OPTIONS = "-Dbitchord.quitAfterSeconds=10 -Xlog:class+load:file=classes.txt"
Push-Location $env:TEMP
Start-Process "$app\BitChord.exe" -Wait
Pop-Location
Remove-Item env:JAVA_TOOL_OPTIONS
$ready = @(Select-String -Path "$env:TEMP\classes.txt" -Pattern 'shared objects file \(top\)').Count
Check "the app opens with its classes ready ($ready)" ($ready -gt 3000)

Write-Host '== Updating while the app is open'
Set-Content "$app\mine.txt" 'mine'
Start-Process "$app\BitChord.exe"
Start-Sleep 15
Picture 'app'
Check 'the installed app runs' ([bool](Get-Process BitChord -ErrorAction SilentlyContinue))
Check 'the update works' ((Run $Setup '/S') -eq 0)
Check 'the app was closed' (-not (Get-Process BitChord -ErrorAction SilentlyContinue))
Check 'a file of the user''s is still there' ((Get-Content "$app\mine.txt") -eq 'mine')
Check-Nothing-Beside

Write-Host '== A file another program holds'
$before = (Get-ChildItem $app -Recurse -File).Count
$held = [IO.File]::Open("$app\BitChord.exe", 'Open', 'Read', 'None')
try { Check 'the update says it failed' ((Run $Setup '/S') -eq 1) } finally { $held.Dispose() }
Check 'the old version is whole' ((Get-ChildItem $app -Recurse -File).Count -eq $before)
Check-Nothing-Beside

Write-Host '== The windows'
$window = Start-Process $Setup -PassThru
Wait-Until 'the installer opens' { $window.Refresh(); $window.MainWindowTitle -eq 'Update BitChord' }
Start-Sleep 2
Picture 'installer'
Check-Drawn 'the installer' $window.MainWindowHandle
[void]$window.CloseMainWindow()
Check 'it closes' ($window.WaitForExit(10000))
Start-Process "$app\Uninstall.exe"
$uninstaller = { Get-Process Uninstall -ErrorAction SilentlyContinue | Where-Object MainWindowTitle -eq 'Uninstall BitChord' }
Wait-Until 'the uninstaller opens' $uninstaller
Start-Sleep 2
Picture 'uninstaller'
Check-Drawn 'the uninstaller' (& $uninstaller).MainWindowHandle
[void](& $uninstaller).CloseMainWindow()
Wait-Until 'it closes' { -not (Get-Process Uninstall -ErrorAction SilentlyContinue) }
Check 'closing it removed nothing' (Test-Path "$app\BitChord.exe")

Write-Host '== Uninstalling'
[void](Run "$app\Uninstall.exe" '/S')
Wait-Until 'the app is gone' { -not (Test-Path "$app\BitChord.exe") -and -not (Test-Path "$app\installed-files.txt") }
Wait-Until 'the uninstaller cleared up after itself' { -not (Get-ChildItem $env:TEMP -Filter 'BitChord-uninstall-*') }
$left = (Get-ChildItem $app -Recurse).FullName
Check "only the user's file is left: $left" ("$left" -eq "$app\mine.txt")
Check 'Windows no longer lists it' (-not (Test-Path $key))
Check 'the shortcuts are gone' (-not (Test-Path $menu) -and -not (Test-Path $desktop))
Check 'the settings are kept' ((Get-Content "$data\check.txt") -eq 'mine')
if ($script:failed) { throw "$($script:failed.Count) failed: $($script:failed -join '; ')" }
Remove-Item "$app\mine.txt", $app
Write-Host 'All of it works.'
