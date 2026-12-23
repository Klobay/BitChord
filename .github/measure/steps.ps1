function Heap { Write-Host "   heap $((jcmd (App).Id GC.heap_info) -match 'total' -join ' ')" }
Start-Sleep 15; Mem 'idle on Home'; Heap; Detail
foreach ($i in 1..3) { Click 560 78; Start-Sleep 2; Wheel 500 500 10; Click 655 78; Start-Sleep 1; Click 455 78; Start-Sleep 1; Wheel 500 500 20 }
Mem 'browsed'; Heap
Start-Sleep 30; Mem 'rested 30 s'; Heap
foreach ($i in 1..5) {
    Get-Process BitChord | Stop-Process -Force; Start-Sleep 3
    $clock = [Diagnostics.Stopwatch]::StartNew(); Start-Process $exe
    while ($clock.Elapsed.TotalSeconds -lt 60 -and -not (Get-Process BitChord -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0)) { Start-Sleep -Milliseconds 50 }
    Write-Host ("window after {0:n1} s again" -f $clock.Elapsed.TotalSeconds); Start-Sleep 6
}
