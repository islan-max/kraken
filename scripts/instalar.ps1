#Requires -RunAsAdministrator
# Instala o kraken para o usuário atual: compila a versão final, copia para
# %LOCALAPPDATA%\Programs\kraken e cria a tarefa "kraken" que abre ele como administrador no logon.
# Desfazer: scripts\desinstalar.ps1

$ErrorActionPreference = 'Stop'
$raiz = Split-Path $PSScriptRoot -Parent
$destino = Join-Path $env:LOCALAPPDATA 'Programs\kraken'
$exe = Join-Path $destino 'kraken.exe'

Write-Host 'Compilando a versão final...'
# O cargo escreve o andamento no stderr; no PowerShell 5.1 isso viraria erro com 'Stop'.
Push-Location $raiz
try { $ErrorActionPreference = 'Continue'; cargo build --release 2>&1 | Out-Host } finally { $ErrorActionPreference = 'Stop'; Pop-Location }
if ($LASTEXITCODE -ne 0) { throw 'A compilação falhou.' }

# Fecha o kraken que estiver rodando antes de trocar o arquivo.
if (Test-Path $exe) {
    & $exe --sair
    # O arquivo só fica livre quando o programa termina de verdade.
    $aberto = Get-Process kraken -ErrorAction SilentlyContinue
    if ($aberto) { $aberto | Wait-Process -Timeout 20 -ErrorAction SilentlyContinue }
    if (Get-Process kraken -ErrorAction SilentlyContinue) { throw 'O kraken não fechou. Nada foi trocado.' }
}
Get-Process kraken-painel -ErrorAction SilentlyContinue | Stop-Process -Force
New-Item -ItemType Directory -Force $destino | Out-Null
Copy-Item (Join-Path $raiz 'target\release\kraken.exe') $exe -Force
Copy-Item (Join-Path $raiz 'target\release\kraken-painel.exe') $destino -Force

$usuario = [System.Security.Principal.WindowsIdentity]::GetCurrent().Name
$acao = New-ScheduledTaskAction -Execute $exe
$gatilho = New-ScheduledTaskTrigger -AtLogOn -User $usuario
$quem = New-ScheduledTaskPrincipal -UserId $usuario -LogonType Interactive -RunLevel Highest
$opcoes = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
    -ExecutionTimeLimit ([TimeSpan]::Zero) -StartWhenAvailable -Priority 4 # o padrão (7) é o de tarefa em segundo plano
Register-ScheduledTask -TaskName 'kraken' -Action $acao -Trigger $gatilho -Principal $quem -Settings $opcoes `
    -Description 'kraken: dock e shell próprios (abre como administrador no logon)' -Force | Out-Null

Start-ScheduledTask -TaskName 'kraken'
Write-Host "kraken instalado em $destino e aberto. Ele abre sozinho no próximo logon."
