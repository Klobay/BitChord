Start-Sleep 5; Mem 'just open'
Start-Sleep 20; Mem 'idle on Home'
Wheel 500 500 40; Start-Sleep 2; Mem 'Home scrolled'
foreach ($i in 1..3) { Click 560 78; Start-Sleep 2; Wheel 500 500 10; Click 655 78; Start-Sleep 1; Click 455 78; Start-Sleep 1; Wheel 500 500 20 }
Mem 'browsed'
Click 753 78; Start-Sleep 3; Picture 'library'
$w = (App).MainWindowHandle
[void][M.U]::ShowWindow($w, 6); Start-Sleep 25; Mem 'minimised 25 s'; $c = (App).CPU; Start-Sleep 10; Write-Host "cpu while minimised: $((App).CPU - $c) s in 10 s"
Detail
