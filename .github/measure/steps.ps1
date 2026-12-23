function Heap { Write-Host "   heap $((jcmd (App).Id GC.heap_info) -match 'total' -join ' ')" }
function Busy($what) { $c = (App).CPU; Start-Sleep 8; Write-Host ("cpu while {0}: {1:n1} s in 8 s" -f $what, ((App).CPU - $c)) }
Start-Sleep 15; Mem 'idle on Home'
foreach ($i in 1..3) { Click 560 78; Start-Sleep 2; Wheel 500 500 10; Click 655 78; Start-Sleep 1; Click 455 78; Start-Sleep 1; Wheel 500 500 20 }
Mem 'browsed'; Heap
Click 753 78; Start-Sleep 1
$w = (App).MainWindowHandle
[void][M.U]::ShowWindow($w, 3); Start-Sleep 3; Click 606 25; Start-Sleep 2; Click 160 410; Start-Sleep 3
Click 560 150; Start-Sleep 6; Mem 'playing'; Heap
Click 150 690; Start-Sleep 5; Mem 'player open'; Busy 'player open'
[void][M.U]::ShowWindow($w, 6); Start-Sleep 20; Mem 'minimised'; Heap; Busy 'minimised'
[void][M.U]::ShowWindow($w, 9); Start-Sleep 3; Picture 'back'; Mem 'back again'
foreach ($i in 1..4) {
    Get-Process BitChord | Stop-Process -Force; Start-Sleep 3
    $clock = [Diagnostics.Stopwatch]::StartNew(); Start-Process $exe
    while ($clock.Elapsed.TotalSeconds -lt 60 -and -not (Get-Process BitChord -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0)) { Start-Sleep -Milliseconds 50 }
    Write-Host ("window after {0:n1} s again" -f $clock.Elapsed.TotalSeconds); Start-Sleep 6
}
