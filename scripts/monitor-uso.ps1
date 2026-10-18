<#
.SYNOPSIS
  Mede quanto o Colmeia está consumindo no Windows: a janela, o WebView2,
  cada agente claude e tudo o que eles abriram (shells, MCP, ferramentas).

.EXAMPLE
  .\scripts\monitor-uso.ps1                 # uma amostra de 5 s
  .\scripts\monitor-uso.ps1 -Segundos 30    # média/pico em 30 s
  .\scripts\monitor-uso.ps1 -Continuo       # repete até Ctrl+C
#>
param(
    [int]$Segundos = 5,
    [int]$Intervalo = 1,
    [switch]$Continuo
)

$ErrorActionPreference = 'Stop'
$nucleos = [Environment]::ProcessorCount

function Get-Arvore {
    $procs = Get-CimInstance Win32_Process
    # A raiz é a janela: colmeia.exe sem argumento "mcp" (os "colmeia.exe mcp" são filhos dos agentes).
    $raiz = $procs | Where-Object { $_.Name -eq 'colmeia.exe' -and $_.CommandLine -notmatch '\smcp(\s|$)' } |
        Sort-Object CreationDate | Select-Object -First 1
    if (-not $raiz) { throw "colmeia.exe não está rodando (nenhum processo da janela encontrado)." }

    $filhos = @{}
    foreach ($p in $procs) {
        if (-not $filhos.ContainsKey([int]$p.ParentProcessId)) { $filhos[[int]$p.ParentProcessId] = @() }
        $filhos[[int]$p.ParentProcessId] += $p
    }

    # Cada descendente recebe o grupo do ancestral mais próximo que define papel.
    $saida = @()
    $fila = New-Object System.Collections.Queue
    $fila.Enqueue(@($raiz, 'Janela (colmeia.exe)'))
    while ($fila.Count) {
        $p, $grupo = $fila.Dequeue()
        $saida += [pscustomobject]@{ Pid = [int]$p.ProcessId; Nome = $p.Name; Grupo = $grupo }
        foreach ($f in $filhos[[int]$p.ProcessId]) {
            # ParentProcessId é reaproveitado pelo Windows: filho criado antes do pai não é filho.
            if ($f.CreationDate -lt $p.CreationDate) { continue }
            $g = switch -Regex ($f.Name) {
                '^msedgewebview2\.exe$' { 'WebView2 (interface)'; break }
                '^claude\.exe$'         { "Agente claude PID $($f.ProcessId)"; break }
                default                 { $grupo }
            }
            $fila.Enqueue(@($f, $g))
        }
    }
    $saida
}

function Get-Cpu([int[]]$pids) {
    $t = @{}
    foreach ($p in Get-Process -Id $pids -ErrorAction SilentlyContinue) {
        try { $t[$p.Id] = $p.TotalProcessorTime.TotalMilliseconds } catch { }  # processo protegido
    }
    $t
}

function Measure-Uma {
    $arvore = Get-Arvore
    $pids = $arvore.Pid
    $amostras = @()
    $antes = Get-Cpu $pids; $t0 = Get-Date
    for ($i = 0; $i -lt [math]::Max(1, [int]($Segundos / $Intervalo)); $i++) {
        Start-Sleep -Seconds $Intervalo
        $depois = Get-Cpu $pids; $t1 = Get-Date
        $ms = ($t1 - $t0).TotalMilliseconds
        $amostras += , @{ antes = $antes; depois = $depois; ms = $ms }
        $antes = $depois; $t0 = $t1
    }

    $mem = @{}
    foreach ($p in Get-Process -Id $pids -ErrorAction SilentlyContinue) { $mem[$p.Id] = $p }

    $linhas = foreach ($g in $arvore | Group-Object Grupo) {
        $gp = $g.Group.Pid
        $cpus = foreach ($a in $amostras) {
            $d = 0; foreach ($id in $gp) { if ($a.antes[$id] -ne $null -and $a.depois[$id] -ne $null) { $d += $a.depois[$id] - $a.antes[$id] } }
            100 * $d / $a.ms / $nucleos
        }
        $vivos = $gp | Where-Object { $mem.ContainsKey($_) } | ForEach-Object { $mem[$_] }
        [pscustomobject]@{
            Grupo        = $g.Name
            Processos    = $g.Count
            'CPU med %'  = [math]::Round(($cpus | Measure-Object -Average).Average, 1)
            'CPU pico %' = [math]::Round(($cpus | Measure-Object -Maximum).Maximum, 1)
            'RAM MB'     = [math]::Round(($vivos | Measure-Object WorkingSet64 -Sum).Sum / 1MB, 0)
            'Privada MB' = [math]::Round(($vivos | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB, 0)
            Handles      = ($vivos | Measure-Object HandleCount -Sum).Sum
            Threads      = ($vivos | ForEach-Object { $_.Threads.Count } | Measure-Object -Sum).Sum
        }
    }
    $linhas = $linhas | Sort-Object 'RAM MB' -Descending
    $os = Get-CimInstance Win32_OperatingSystem
    $totalMB = [math]::Round($os.TotalVisibleMemorySize / 1KB, 0)
    $soma = ($linhas | Measure-Object 'RAM MB' -Sum).Sum

    Write-Host ("`n{0:HH:mm:ss}  Colmeia: {1} processos, janela de {2} s, {3} núcleos (CPU % = da máquina inteira)" -f (Get-Date), $arvore.Count, $Segundos, $nucleos)
    $linhas | Format-Table -AutoSize | Out-String -Width 200 | Write-Host
    Write-Host ("TOTAL  RAM {0} MB ({1:N1}% de {2} MB)   Privada {3} MB   CPU média {4}%`n" -f `
        $soma, (100 * $soma / $totalMB), $totalMB, ($linhas | Measure-Object 'Privada MB' -Sum).Sum,
        [math]::Round(($linhas | Measure-Object 'CPU med %' -Sum).Sum, 1))
}

do { Measure-Uma } while ($Continuo)
