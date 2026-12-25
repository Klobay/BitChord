Start-Sleep 12
$w = (App).MainWindowHandle
[void][M.U]::MoveWindow($w, 0, 0, 1600, 1000, $true); [void][M.U]::SetForegroundWindow($w); Start-Sleep 4
Mem 'idle on Home'; Picture 'home'; Busy 'idle on Home'; Detail; Owners
Wheel 800 600 20; Start-Sleep 1; Wheel 800 600 20 120; Start-Sleep 1; Frames; Mem 'scrolled Home'; Picture 'scrolled'
Click 700 26; Start-Sleep 5; Picture 'tab2'; Wheel 800 600 20; Start-Sleep 2; Frames; Mem 'explore'; Owners
Click 915 26; Start-Sleep 4; Picture 'library'; Mem 'library'
Click 598 26; Start-Sleep 3; Frames; Click 740 820; Start-Sleep 4; Frames; Mem 'album'; Picture 'album'
Click 230 608; Start-Sleep 10; Frames; Mem 'playing'; Picture 'playing'; Busy 'playing'
Click 300 960; Start-Sleep 6; Frames; Mem 'player'; Picture 'player'; Busy 'player'; Click 800 40; Start-Sleep 3; Frames
[void][M.U]::ShowWindow($w, 6); Start-Sleep 12; Mem 'minimised'; Busy 'minimised'
[void][M.U]::ShowWindow($w, 9); Start-Sleep 4; Mem 'back again'; Detail; Owners
