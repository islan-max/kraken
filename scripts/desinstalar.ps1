#Requires -RunAsAdministrator
# Remove o kraken: fecha, apaga a tarefa de logon, devolve a barra do Windows e apaga os arquivos.
# Mantém os dados e o log em %LOCALAPPDATA%\kraken.

$ErrorActionPreference = 'Continue'
$destino = Join-Path $env:LOCALAPPDATA 'Programs\kraken'
$exe = Join-Path $destino 'kraken.exe'

if (Test-Path $exe) {
    & $exe --sair
    Start-Sleep -Milliseconds 800
    # Antes do kraken, ou ele abriria de novo.
    Get-Process kraken-vigia -ErrorAction SilentlyContinue | Stop-Process -Force
    Get-Process kraken -ErrorAction SilentlyContinue | Stop-Process -Force
    & $exe --restaurar
}
Get-Process kraken-painel -ErrorAction SilentlyContinue | Stop-Process -Force
# Deixa terminar o vídeo de uma gravação.
Get-Process kraken-gravador -ErrorAction SilentlyContinue | Wait-Process -Timeout 20 -ErrorAction SilentlyContinue
Unregister-ScheduledTask -TaskName 'kraken' -Confirm:$false -ErrorAction SilentlyContinue
Remove-Item $destino -Recurse -Force -ErrorAction SilentlyContinue
Write-Host 'kraken removido. A barra do Windows voltou.'
