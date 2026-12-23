function Heap { Write-Host "   heap $((jcmd (App).Id GC.heap_info) -match 'total' -join ' ')" }
Start-Sleep 15; Mem 'idle on Home'; Heap
Wheel 500 500 40; Start-Sleep 2; Mem 'Home scrolled'; Heap
foreach ($i in 1..3) { Click 560 78; Start-Sleep 2; Wheel 500 500 10; Click 655 78; Start-Sleep 1; Click 455 78; Start-Sleep 1; Wheel 500 500 20 }
Mem 'browsed'; Heap
Click 753 78; Start-Sleep 1
$w = (App).MainWindowHandle
[void][M.U]::ShowWindow($w, 3); Start-Sleep 3; Click 606 25; Start-Sleep 2; Click 160 410; Start-Sleep 3; Picture 'local'
Click 560 150; Start-Sleep 6; Mem 'playing'; Heap; Picture 'playing'
Click 150 690; Start-Sleep 5; Mem 'player open'; Heap; Picture 'player'; $c = (App).CPU; Start-Sleep 10; Write-Host "cpu while player open: $((App).CPU - $c) s in 10 s"
[void][M.U]::ShowWindow($w, 6); Start-Sleep 25; Mem 'minimised 25 s'; Heap; $c = (App).CPU; Start-Sleep 10; Write-Host "cpu while minimised: $((App).CPU - $c) s in 10 s"
