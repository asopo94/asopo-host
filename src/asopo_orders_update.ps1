# Asopo Host: actualizacion ordenada desde la consola. Lo escribe y lo lanza el propio Host como tarea SYSTEM.
# El instalador ya llega comprobado (firma de la version + SHA-256); aqui se vuelve a comprobar el SHA-256.
# Silencioso, sin reinicio. Conserva identidad y contrasena.
$ErrorActionPreference='Continue'; $ProgressPreference='SilentlyContinue'
$dir='__DIR__'; $msi='__MSI__'; $sha='__SHA__'; $build='__BUILD__'
$out=Join-Path $dir 'update-result.txt'
function W($s){ Add-Content -Path $out -Value $s -Encoding UTF8 }
function Fin($c){ W 'FIN'; Remove-Item $msi -Force -ErrorAction SilentlyContinue; & "$env:SystemRoot\System32\schtasks.exe" /delete /tn AsopoHostSelfUpdate /f | Out-Null; exit $c }
Set-Content -Path $out -Value "INICIO $(Get-Date -Format s) $(whoami) build=$build" -Encoding UTF8
if(-not (Test-Path $msi)){ W 'ABORT falta el instalador'; Fin 1 }
if((Get-FileHash $msi -Algorithm SHA256).Hash -ne $sha){ W 'ABORT hash del MSI distinto'; Fin 1 }
$cm=@(Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'Asopo Host.exe' -and $_.CommandLine -match '--cm' }).Count
W "CM $cm"
if($cm -gt 0){ W 'ABORT hay una sesion remota abierta'; Fin 1 }
$pr=Start-Process msiexec.exe -ArgumentList "/i ""$msi"" /qn /norestart /l*v ""$dir\install.log""" -PassThru -Wait
W "MSI_EXIT $($pr.ExitCode)"
Start-Sleep -Seconds 8
W ("SVC " + (Get-Service 'Asopo Host' -ErrorAction SilentlyContinue).Status)
$u=Get-ItemProperty 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*' -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -eq 'Asopo Host' }
W ("ARP count=$(@($u).Count) ver=" + (@($u) | ForEach-Object { $_.DisplayVersion }))
# Bandeja: el MSI la lanza en la sesion 0 (invisible). Se pasa a la sesion del usuario que tiene la pantalla.
Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'Asopo Host.exe' -and $_.CommandLine -match '--tray' -and $_.SessionId -eq 0 } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force }
Start-Sleep -Milliseconds 800
$user=(Get-CimInstance Win32_ComputerSystem).UserName
if($user -and @(Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'Asopo Host.exe' -and $_.CommandLine -match '--tray' }).Count -eq 0){
  $tn='AsopoHostTrayOnce'
  $a=New-ScheduledTaskAction -Execute 'C:\Program Files\Asopo Host\Asopo Host.exe' -Argument '--tray'
  $pp=New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Limited
  $null=Register-ScheduledTask -TaskName $tn -Action $a -Principal $pp -Force
  Start-ScheduledTask -TaskName $tn; Start-Sleep -Seconds 3
  Unregister-ScheduledTask -TaskName $tn -Confirm:$false
}
Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'Asopo Host.exe' } | ForEach-Object { W ("PROC pid=$($_.ProcessId) sess=$($_.SessionId) " + (($_.CommandLine -replace '^.*?exe"?','').Trim())) }
Fin 0
