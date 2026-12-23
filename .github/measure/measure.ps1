$ErrorActionPreference = 'Continue'
$run = $env:MEASURE_RUN
$work = "$env:RUNNER_TEMP\m"; New-Item -ItemType Directory -Force $work | Out-Null
gh run download $run -R $env:GITHUB_REPOSITORY -n BitChord-windows -D $work
$zip = Get-ChildItem "$work\*portable.zip"; 7z x $zip.FullName "-o$work\app" -y | Out-Null
Invoke-WebRequest https://download.sysinternals.com/files/VMMap.zip -OutFile "$work\vmmap.zip"; Expand-Archive "$work\vmmap.zip" "$work\vmmap"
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

$env:JAVA_TOOL_OPTIONS = '-XX:NativeMemoryTracking=summary -Dskiko.fps.enabled=true -Dskiko.fps.periodSeconds=2.0'
$exe = (Get-ChildItem "$work\app" -Recurse -Filter BitChord.exe | Select-Object -First 1).FullName
$cfg = Get-ChildItem "$work\app" -Recurse -Filter BitChord.cfg | Select-Object -First 1
$text = (Get-Content $cfg.FullName -Raw) -replace '-Xmx384m', '-Xmx256m'
$text = $text -replace 'java-options=-XX:\+AutoCreateSharedArchive\r?\n', '' -replace 'java-options=-XX:SharedArchiveFile=[^\r\n]*\r?\n', ''
$more = @('-Xlog:gc:file=C:\gc.txt')
if ($env:MEASURE_HEAP -eq 'g1-lazy') { $more += '-XX:GCTimeRatio=4' }
if ($env:MEASURE_HEAP -like 'serial*') { $text = $text -replace 'java-options=-XX:(\+UseG1GC|G1Periodic\w+=\d+|ParallelGCThreads=2|ConcGCThreads=1)\r?\n', ''; $more += '-XX:+UseSerialGC' }
if ($env:MEASURE_HEAP -eq 'serial-small') { $more += '-Xmn24m' }
$text = $text -replace '(java-options=-Xms32m)', ("`$1" + (($more | ForEach-Object { "`r`njava-options=$_" }) -join ''))
[IO.File]::WriteAllText($cfg.FullName, $text)
Select-String -Path $cfg.FullName -Pattern 'java-options=-X' | ForEach-Object { $_.Line } | Write-Host
$clock = [Diagnostics.Stopwatch]::StartNew()
$p = Start-Process $exe -PassThru -RedirectStandardOutput "$work\out.txt" -RedirectStandardError "$work\err.txt"
while ($clock.Elapsed.TotalSeconds -lt 60 -and -not (Get-Process BitChord | Where-Object MainWindowHandle -ne 0)) { Start-Sleep -Milliseconds 100 }
Write-Host ("window after {0:n1} s" -f $clock.Elapsed.TotalSeconds)
function App { Get-Process BitChord | Sort-Object WorkingSet64 -Descending | Select-Object -First 1 }
function Mem($label) {
    $a = App
    $private = (Get-Counter "\Process(BitChord*)\Working Set - Private" -ErrorAction SilentlyContinue).CounterSamples | Measure-Object CookedValue -Maximum
    Write-Host ("== {0,-28} task-manager {1,5:n0} MB  working set {2,5:n0} MB  private {3,5:n0} MB  peak ws {4,5:n0} MB  threads {5}  cpu {6:n0} s" -f $label, ($private.Maximum / 1MB), ($a.WorkingSet64 / 1MB), ($a.PrivateMemorySize64 / 1MB), ($a.PeakWorkingSet64 / 1MB), $a.Threads.Count, $a.CPU)
}
function Detail {
    $a = App
    (jcmd $a.Id VM.native_memory summary) -match '^-|Total' | ForEach-Object { "$_" -replace '\s+', ' ' } | Where-Object { $_ -match 'committed=(\d+)KB' -and [int]$Matches[1] -gt 3000 } | Write-Host
    jcmd $a.Id GC.heap_info | Write-Host
    Start-Process "$work\vmmap\vmmap64.exe" "-accepteula -p $($a.Id) $work\v.csv" -Wait
    Get-Content "$work\v.csv" -ErrorAction SilentlyContinue | Select-Object -First 40 | Write-Host
}
function Click($x, $y) { [void][M.U]::SetCursorPos($x, $y); Start-Sleep -Milliseconds 150; [M.U]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60; [M.U]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero) }
function Wheel($x, $y, $n) { [void][M.U]::SetCursorPos($x, $y); 1..$n | ForEach-Object { [M.U]::mouse_event(0x800, 0, 0, -120, [UIntPtr]::Zero); Start-Sleep -Milliseconds 40 } }
function Picture($name) {
    $s = [Windows.Forms.Screen]::PrimaryScreen.Bounds; $b = [Drawing.Bitmap]::new($s.Width, $s.Height); $g = [Drawing.Graphics]::FromImage($b); $g.CopyFromScreen($s.Location, [Drawing.Point]::Empty, $s.Size)
    $m = [IO.MemoryStream]::new(); $c = [Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object MimeType -eq 'image/jpeg'; $q = [Drawing.Imaging.EncoderParameters]::new(1); $q.Param[0] = [Drawing.Imaging.EncoderParameter]::new([Drawing.Imaging.Encoder]::Quality, [long]45)
    $b.Save($m, $c, $q); Write-Host "PIC $name $($s.Width)x$($s.Height) $([Convert]::ToBase64String($m.ToArray()))"
}
. "$PSScriptRoot/steps.ps1"
Write-Host '--- log'; Get-Content "$env:USERPROFILE\.local\state\bitchord\desktop.log" -Tail 60 -ErrorAction SilentlyContinue | Write-Host
Get-Content "$work\out.txt" -Tail 60 | Write-Host; Get-Content "$work\err.txt" -Tail 10 | Write-Host
exit 0
