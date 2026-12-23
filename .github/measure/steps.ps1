function Heap { Write-Host "   heap $((jcmd (App).Id GC.heap_info) -match 'total' -join ' ')" }
Start-Sleep 15; Mem 'idle on Home'; Heap
foreach ($i in 1..3) { Click 560 78; Start-Sleep 2; Wheel 500 500 10; Click 655 78; Start-Sleep 1; Click 455 78; Start-Sleep 1; Wheel 500 500 20; Mem "browsed $i" }
Heap
Start-Sleep 35; Mem 'rested 35 s'; Heap
$pauses = Select-String -Path C:\gc.txt -Pattern 'Pause.* ([\d.]+)ms' | ForEach-Object { [double]$_.Matches[0].Groups[1].Value }
Write-Host "   heap pauses: $($pauses.Count), total $(($pauses | Measure-Object -Sum).Sum) ms, longest $(($pauses | Sort-Object -Descending | Select-Object -First 5) -join ' ')"
