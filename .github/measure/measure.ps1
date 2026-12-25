$ErrorActionPreference = 'Continue'
$work = "$env:RUNNER_TEMP\m"; New-Item -ItemType Directory -Force $work | Out-Null
Invoke-WebRequest https://download.sysinternals.com/files/VMMap.zip -OutFile "$work\vmmap.zip"; Expand-Archive "$work\vmmap.zip" "$work\vmmap"
Set-DisplayResolution -Width 1920 -Height 1080 -Force -ErrorAction SilentlyContinue
Get-CimInstance Win32_Processor | Format-List Name, NumberOfLogicalProcessors
Get-CimInstance Win32_VideoController | Format-List Name, CurrentHorizontalResolution, CurrentVerticalResolution, CurrentRefreshRate
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace M -Name U -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, int d, UIntPtr e);
[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr w, int c);
[DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr w, int x, int y, int cx, int cy, bool r);
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr w);
'@
# Songs of its own to play: three minutes of a plain beat.
function Song($name, $bpm) {
    $rate = 44100; $n = $rate * 180; $bytes = [byte[]]::new(44 + $n * 2); $w = [IO.BinaryWriter]::new([IO.MemoryStream]::new($bytes))
    $w.Write([Text.Encoding]::ASCII.GetBytes('RIFF')); $w.Write([int](36 + $n * 2)); $w.Write([Text.Encoding]::ASCII.GetBytes('WAVEfmt ')); $w.Write(16); $w.Write([int16]1); $w.Write([int16]1); $w.Write($rate); $w.Write($rate * 2); $w.Write([int16]2); $w.Write([int16]16); $w.Write([Text.Encoding]::ASCII.GetBytes('data')); $w.Write([int]($n * 2))
    $beat = [int]($rate * 60 / $bpm); $hit = [byte[]]::new($beat * 2)
    for ($i = 0; $i -lt $beat; $i++) { $v = [int](20000 * [Math]::Exp(-$i / 3000.0) * [Math]::Sin($i * 0.012)); [BitConverter]::GetBytes([int16]$v).CopyTo($hit, $i * 2) }
    for ($at = 44; $at + $hit.Length -le $bytes.Length; $at += $hit.Length) { $hit.CopyTo($bytes, $at) }
    [IO.File]::WriteAllBytes("$env:USERPROFILE\Music\$name.wav", $bytes)
}
New-Item -ItemType Directory -Force "$env:USERPROFILE\Music" | Out-Null
Song 'Tester - One' 120; Song 'Tester - Two' 126; Song 'Tester - Three' 100

$kits = "${env:ProgramFiles(x86)}\Windows Kits\10\Debuggers\x64"
if ($env:MEASURE_HEAP -eq 'ust') { Write-Host "umdh there: $(Test-Path $kits\umdh.exe)"; Start-Process "$kits\gflags.exe" '/i BitChord.exe +ust' -Wait; $k = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\BitChord.exe'; Set-ItemProperty $k StackTraceDatabaseSizeInMb 256 -Type DWord; Get-ItemProperty $k | Out-String | Write-Host }
$env:_NT_SYMBOL_PATH = "srv*$work\sym*https://msdl.microsoft.com/download/symbols"
# Who holds the heap: the largest places it was asked for.
function Owners {
    if ($env:MEASURE_HEAP -ne 'ust') { return }
    & "$kits\umdh.exe" "-p:$($p.Id)" "-f:$work\u.txt" 2>&1 | Select-Object -Last 5 | Write-Host
    $all = [Collections.Generic.List[object]]::new(); $now = $null
    foreach ($l in [IO.File]::ReadLines("$work\u.txt")) {
        if ($l -match '^\s*([0-9A-Fa-f]+) bytes \+ [0-9A-Fa-f]+ at [0-9A-Fa-f]+ by BackTrace([0-9A-Fa-f]+)') { $k = $Matches[2]; $n = [Convert]::ToInt64($Matches[1], 16); if (-not $sizes) { $sizes = @{}; $counts = @{} }; $sizes[$k] = [long]$sizes[$k] + $n; $counts[$k] = [int]$counts[$k] + 1; $now = $null }
        elseif ($l -match 'BackTrace([0-9A-Fa-f]+)') { $now = $Matches[1]; if (-not $traces) { $traces = @{} }; if (-not $traces[$now]) { $traces[$now] = [Collections.Generic.List[string]]::new() } else { $now = $null } }
        elseif ($now -and $l.Trim()) { $traces[$now].Add($l.Trim()) }
        elseif (-not $l.Trim()) { $now = $null }
    }
    if (-not $sizes) { Write-Host 'nothing read'; Get-Content "$work\u.txt" -TotalCount 60 | Write-Host; return }
    Get-Content "$work\u.txt" -TotalCount 40 | Write-Host
    Write-Host "traces $($sizes.Count) bytes $(($sizes.Values | Measure-Object -Sum).Sum)"
    $mods = @{}
    foreach ($k in $sizes.Keys) { $f = if ($traces -and $traces[$k]) { $traces[$k] | Where-Object { $_ -notmatch '^(ntdll|ucrtbase|KERNELBASE|verifier|msvcrt)' } | Select-Object -First 1 }; $m = "$f" -replace '[!+].*', ''; $mods[$m] = [long]$mods[$m] + $sizes[$k] }
    $mods.GetEnumerator() | Sort-Object Value -Descending | Select-Object -First 15 | ForEach-Object { Write-Host ("   {0,8:n1} MB {1}" -f ($_.Value / 1MB), $_.Key) }
    $sizes.GetEnumerator() | Sort-Object Value -Descending | Select-Object -First 30 | ForEach-Object { Write-Host ("   {0,8:n2} MB in {1}: {2}" -f ($_.Value / 1MB), $counts[$_.Key], (@($(if ($traces) { $traces[$_.Key] }) | Where-Object { $_ -notmatch '^ntdll' } | Select-Object -First 9 | ForEach-Object { $_ -replace '\s*\(.*', '' }) -join ' < ')) }
}
$env:BITCHORD_FRAMES = '1'; $env:BITCHORD_LOG = '1'; $env:BITCHORD_QUIET = '1'
foreach ($run in $env:MEASURE_RUN -split " ") {
Write-Host "######## run $run"; Remove-Item "$env:APPDATA\BitChord", "$env:LOCALAPPDATA\BitChord", "$work\app", "$work\get" -Recurse -Force -ErrorAction SilentlyContinue; $script:seen = 0
gh run download $run -R $env:GITHUB_REPOSITORY -n BitChord-rust -D "$work\get"; 7z x (Get-ChildItem "$work\get\*portable.zip").FullName "-o$work\app" -y | Out-Null
$exe = (Get-ChildItem "$work\app" -Recurse -Filter BitChord.exe | Select-Object -First 1).FullName
$clock = [Diagnostics.Stopwatch]::StartNew()
$p = Start-Process $exe -PassThru -RedirectStandardOutput "$work\out.txt" -RedirectStandardError "$work\err.txt"
while ($clock.Elapsed.TotalSeconds -lt 60 -and -not (Get-Process BitChord -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0)) { Start-Sleep -Milliseconds 20 }
Write-Host ("window after {0:n2} s" -f $clock.Elapsed.TotalSeconds)
function App { Get-Process -Id $p.Id }
$script:seen = 0
# What the app wrote of its frames since the last time.
function Frames { $f = @(Get-Content "$work\err.txt" -ErrorAction SilentlyContinue | Where-Object { $_ -match ' frames in ' }); $f | Select-Object -Skip $script:seen | ForEach-Object { Write-Host "      $_" }; $script:seen = $f.Count }
function Mem($label) {
    $a = App
    $c = (Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | Where-Object IDProcess -eq $a.Id).WorkingSetPrivate
    $web = (Get-Process msedgewebview2 -ErrorAction SilentlyContinue | Measure-Object PrivateMemorySize64 -Sum)
    Write-Host ("== {0,-28} task-manager {1,5:n0} MB  working set {2,5:n0} MB  private {3,5:n0} MB  peak ws {4,5:n0} MB  threads {5}  handles {8}  cpu {6:n1} s  webview {7:n0} MB" -f $label, ($c / 1MB), ($a.WorkingSet64 / 1MB), ($a.PrivateMemorySize64 / 1MB), ($a.PeakWorkingSet64 / 1MB), $a.Threads.Count, $a.CPU, ($web.Sum / 1MB), $a.HandleCount)
}
function Detail {
    Remove-Item "$work\v.csv" -ErrorAction SilentlyContinue
    Start-Process "$work\vmmap\vmmap64.exe" "-accepteula -p $($p.Id) $work\v.csv" -Wait
    Get-Content "$work\v.csv" -ErrorAction SilentlyContinue | Select-Object -First 30 | Write-Host
    # The largest pieces of memory of its own.
    Get-Content "$work\v.csv" -ErrorAction SilentlyContinue | Select-Object -Skip 30 | Where-Object { $_ -match '^"[0-9A-F]{8,}' } | ConvertFrom-Csv -Header a, type, size, com, priv, tws, pws, sws, xws, lws, blocks, prot, det | Sort-Object { [int](($_.pws -replace ',', '') + 0) } -Descending | Select-Object -First 25 | ForEach-Object { "$($_.a) $($_.type) size $($_.size) committed $($_.com) private-ws $($_.pws) blocks $($_.blocks) $($_.prot) $($_.det)" } | Write-Host
}
function Busy($what, $s = 6) { Frames; $c = (App).CPU; Start-Sleep $s; Write-Host ("cpu {0}: {1:n0}% of one core" -f $what, (((App).CPU - $c) * 100 / $s)); Frames }
function Click($x, $y) { [void][M.U]::SetCursorPos($x, $y); Start-Sleep -Milliseconds 150; [M.U]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60; [M.U]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero) }
function Wheel($x, $y, $n, $d = -120) { [void][M.U]::SetCursorPos($x, $y); 1..$n | ForEach-Object { [M.U]::mouse_event(0x800, 0, 0, $d, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60 } }
function Keys($k) { [Windows.Forms.SendKeys]::SendWait($k) }
function Picture($name) {
    $s = [Windows.Forms.Screen]::PrimaryScreen.Bounds; $b = [Drawing.Bitmap]::new($s.Width, $s.Height); $g = [Drawing.Graphics]::FromImage($b); $g.CopyFromScreen($s.Location, [Drawing.Point]::Empty, $s.Size)
    $m = [IO.MemoryStream]::new(); $c = [Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object MimeType -eq 'image/jpeg'; $q = [Drawing.Imaging.EncoderParameters]::new(1); $q.Param[0] = [Drawing.Imaging.EncoderParameter]::new([Drawing.Imaging.Encoder]::Quality, [long]50)
    $b.Save($m, $c, $q); Write-Host "`nPIC $name $($s.Width)x$($s.Height) $([Convert]::ToBase64String($m.ToArray()))"
}
. "$PSScriptRoot/steps.ps1"
Write-Host '--- log'; Get-Content "$work\err.txt" | Where-Object { $_ -notmatch ' frames in |pictures |compiled a ' } | Select-Object -Last 90 | Write-Host
Stop-Process -Id $p.Id -Force; Start-Sleep 2
}
exit 0
