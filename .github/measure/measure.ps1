$ErrorActionPreference = 'Continue'
$work = "$env:RUNNER_TEMP\m"
$builds = [ordered]@{ old = '51340660934'; new = '51360687044'; newWithClassFile = '51352181702' }
$exes = @{}
foreach ($n in $builds.Keys) {
    gh run download $builds[$n] -R $env:GITHUB_REPOSITORY -n BitChord-windows -D "$work\$n"
    7z x (Get-ChildItem "$work\$n\*portable.zip").FullName "-o$work\$n\app" -y | Out-Null
    $exes[$n] = (Get-ChildItem "$work\$n\app" -Recurse -Filter BitChord.exe | Select-Object -First 1).FullName
}
Get-CimInstance Win32_Processor | Format-List Name, NumberOfLogicalProcessors
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace M -Name U -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, int d, UIntPtr e);
[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr w, int c);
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


function Shown { Get-Process BitChord -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0 | Select-Object -First 1 }
function Quit { Get-Process BitChord -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 3 }
function Open($n) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    Start-Process $exes[$n] -RedirectStandardOutput "$work\$n.txt" -RedirectStandardError "$work\$n.err"
    while ($clock.Elapsed.TotalSeconds -lt 60 -and -not (Shown)) { Start-Sleep -Milliseconds 50 }
    $clock.Elapsed.TotalSeconds
}
function Click($x, $y) { [void][M.U]::SetCursorPos($x, $y); Start-Sleep -Milliseconds 200; [M.U]::mouse_event(2,0,0,0,[UIntPtr]::Zero); [M.U]::mouse_event(4,0,0,0,[UIntPtr]::Zero) }
$times = @{}; foreach ($n in $builds.Keys) { $times[$n] = @() }
foreach ($round in 0..5) { foreach ($n in $builds.Keys) { $t = Open $n; Start-Sleep 5; Quit; if ($round) { $times[$n] += [Math]::Round($t, 1) } } }
foreach ($n in $builds.Keys) { Write-Host "RACE $n opens in: $($times[$n] -join ' ') s" }

$env:JAVA_TOOL_OPTIONS = '-Dskiko.fps.enabled=true -Dskiko.fps.periodSeconds=2.0'
function Rate($n, $what) {
    $a = @(Get-Content "$work\$n.txt").Count; $c = (Shown).CPU; Start-Sleep 12
    $fps = Get-Content "$work\$n.txt" | Select-Object -Skip $a | Select-String 'FPS (\d+)' | ForEach-Object { $_.Matches[0].Groups[1].Value }
    Write-Host ("RACE $n ${what}: fps {0}, cpu {1:n1} s in 12 s" -f ($fps -join ' '), ((Shown).CPU - $c))
}
foreach ($round in 1..2) { foreach ($n in 'old', 'new') {
    [void](Open $n); $w = (Shown).MainWindowHandle; Start-Sleep 12; [void][M.U]::ShowWindow($w, 3); Start-Sleep 4; Rate $n 'Home'
    Click 606 25; Start-Sleep 2; Click 160 410; Start-Sleep 3; Click 560 150; Start-Sleep 5; Click 150 690; Start-Sleep 5; Rate $n 'player'
    Quit
} }
