# Operador do Windows: recebe tudo por variáveis de ambiente (nada passa
# por linha de comando interpretada) e usa o tipo C# de ULTRON_CS.
#   ULTRON_OP: list | focus | click_point | click_element | type | launch
# Saída: 0 ok; 3 alvo não encontrado; 4 falhou (mensagem no stderr).
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

# Escreve UTF-8 direto nos fluxos (sem depender da página de código do console).
function Write-Raw([System.IO.Stream]$stream, [string]$text) {
    $bytes = [System.Text.Encoding]::UTF8.GetBytes($text)
    $stream.Write($bytes, 0, $bytes.Length)
    $stream.Flush()
}
$stdout = [Console]::OpenStandardOutput()
$stderr = [Console]::OpenStandardError()

function Fail([int]$code, [string]$message) {
    Write-Raw $stderr $message
    exit $code
}

function Start-UltronApp([string]$app, [string]$argLine) {
    # ShellExecute: acha programas registrados (App Paths), atalhos .lnk,
    # documentos e executáveis fora do PATH.
    try {
        $params = @{ FilePath = $app; PassThru = $true; ErrorAction = 'Stop' }
        if ($argLine) { $params.ArgumentList = $argLine }
        $p = Start-Process @params
        if ($p) { return $p.Id } else { return 0 }
    } catch { }
    # Apps do menu Iniciar, incluindo os da Microsoft Store.
    $apps = @()
    try { $apps = @(Get-StartApps) } catch { }
    $hit = $apps | Where-Object { $_.Name -eq $app } | Select-Object -First 1
    if (-not $hit) {
        $hit = $apps | Where-Object { $_.Name.IndexOf($app, [StringComparison]::OrdinalIgnoreCase) -ge 0 } |
            Select-Object -First 1
    }
    if (-not $hit) { Fail 3 "programa não encontrado (PATH, programas registrados ou menu Iniciar): $app" }
    Start-Process -FilePath 'explorer.exe' -ArgumentList ('shell:AppsFolder\' + $hit.AppID)
    return 0
}

function Find-UltronElement($window, [string]$name) {
    $A = [System.Windows.Automation.AutomationElement]
    $exact = New-Object System.Windows.Automation.PropertyCondition($A::NameProperty, $name)
    $el = $window.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $exact)
    if ($el) { return $el }
    $all = $window.FindAll([System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.Condition]::TrueCondition)
    $partial = $null
    foreach ($candidate in $all) {
        $n = $candidate.Current.Name
        if (-not $n -or $candidate.Current.IsOffscreen) { continue }
        if ($n.Trim() -ieq $name) { return $candidate }
        if (-not $partial -and $n.IndexOf($name, [StringComparison]::OrdinalIgnoreCase) -ge 0) { $partial = $candidate }
    }
    return $partial
}

function Click-UltronElement([IntPtr]$hwnd, [string]$name) {
    [UltronWin]::EnsureReachable($hwnd)
    Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
    $window = [System.Windows.Automation.AutomationElement]::FromHandle($hwnd)
    $el = Find-UltronElement $window $name
    if (-not $el) { Fail 3 "elemento '$name' não encontrado na janela" }
    $patterns = @(
        @([System.Windows.Automation.InvokePattern]::Pattern, 'Invoke'),
        @([System.Windows.Automation.TogglePattern]::Pattern, 'Toggle'),
        @([System.Windows.Automation.SelectionItemPattern]::Pattern, 'Select'),
        @([System.Windows.Automation.ExpandCollapsePattern]::Pattern, 'Expand')
    )
    foreach ($entry in $patterns) {
        $pattern = $null
        if ($el.TryGetCurrentPattern($entry[0], [ref]$pattern)) {
            if ($entry[1] -eq 'Expand' -and
                $pattern.Current.ExpandCollapseState -eq [System.Windows.Automation.ExpandCollapseState]::Expanded) {
                $method = 'Collapse'
            } else { $method = $entry[1] }
            [void][UltronWin]::CallWithTimeout($pattern, $method, 5000)
            return $el.Current.Name
        }
    }
    # Sem padrão de ação (links, itens de lista...): clica no centro.
    $r = $el.Current.BoundingRectangle
    if ($r.IsEmpty -or $r.Width -le 0) { Fail 4 "elemento '$name' não é clicável nem visível" }
    [UltronWin]::ClickScreen($hwnd, [int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2))
    return $el.Current.Name
}

try {
    Add-Type -TypeDefinition $env:ULTRON_CS -Language CSharp
    [UltronWin]::Init()
    switch ($env:ULTRON_OP) {
        'list' { Write-Raw $stdout ([UltronWin]::List()) }
        'focus' { [UltronWin]::Focus([UltronWin]::Parse($env:ULTRON_HWND)) }
        'click_point' {
            [UltronWin]::ClickAt([UltronWin]::Parse($env:ULTRON_HWND), [int]$env:ULTRON_X, [int]$env:ULTRON_Y)
        }
        'click_element' {
            $clicked = Click-UltronElement ([UltronWin]::Parse($env:ULTRON_HWND)) $env:ULTRON_ELEMENT
            Write-Raw $stdout ([string]$clicked)
        }
        'type' { [UltronWin]::TypeText([UltronWin]::Parse($env:ULTRON_HWND), $env:ULTRON_TEXT) }
        'launch' { Write-Raw $stdout ([string](Start-UltronApp $env:ULTRON_APP $env:ULTRON_ARGS)) }
        default { Fail 4 "operação desconhecida: $($env:ULTRON_OP)" }
    }
    exit 0
} catch {
    $e = $_.Exception
    while ($e.InnerException) { $e = $e.InnerException }
    Fail 4 $e.Message
}
