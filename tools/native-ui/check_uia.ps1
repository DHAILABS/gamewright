# Drive only the process we launch. No mouse, desktop search or foreground activation.
using namespace System.Windows.Automation

param([Parameter(Mandatory)][string]$Binary)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

function Wait-MenuValue([string]$Description, [scriptblock]$ReadValue) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        $client.Refresh()
        if ($client.HasExited) {
            throw "Menu exited with code $($client.ExitCode) while waiting for $Description"
        }
        $value = & $ReadValue
        if ($value) { return $value }
        Start-Sleep -Milliseconds 100
    } while ($timer.Elapsed.TotalSeconds -lt 30)
    throw "Timed out waiting for $Description. Window '$($client.MainWindowTitle)'. Last tree $script:tree"
}

function Get-MenuControl([string]$Name, [ControlType]$Role) {
    return Wait-MenuValue $Name {
        $root = [AutomationElement]::FromHandle($handle)
        if ($root.Current.ProcessId -ne $client.Id) { throw 'Unexpected window owner' }
        $all = $root.FindAll([TreeScope]::Descendants, [Condition]::TrueCondition)
        $script:tree = @()
        foreach ($element in $all) {
            $info = $element.Current
            $script:tree += "$($info.ControlType.ProgrammaticName) '$($info.Name)'"
            if ($info.ControlType.Id -eq $Role.Id -and $info.Name -ceq $Name) {
                return $element
            }
        }
    }
}

$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Binary).Path)
$start.UseShellExecute = $false
$start.CreateNoWindow = $true
$client = [Diagnostics.Process]::Start($start)
try {
    $handle = Wait-MenuValue 'the menu window' {
        if ($client.MainWindowHandle -ne [IntPtr]::Zero -and $client.MainWindowTitle -eq 'Gamewright') {
            $client.MainWindowHandle
        }
    }
    $box = Get-MenuControl 'Reduce motion' ([ControlType]::CheckBox)
    $slider = Get-MenuControl 'Volume' ([ControlType]::Slider)
    $toggle = $box.GetCurrentPattern([TogglePattern]::Pattern)
    $range = $slider.GetCurrentPattern([RangeValuePattern]::Pattern)
    if ($toggle.Current.ToggleState -ne [ToggleState]::Off -or
        $range.Current.Value -ne 65 -or $range.Current.Minimum -ne 0 -or
        $range.Current.Maximum -ne 100 -or $range.Current.SmallChange -ne 5) {
        throw 'Incorrect initial checkbox state or slider range'
    }
    $toggle.Toggle()
    Wait-MenuValue 'checked state' { $toggle.Current.ToggleState -eq [ToggleState]::On } | Out-Null
    $range.SetValue(80)
    Wait-MenuValue 'volume change' { $range.Current.Value -eq 80 } | Out-Null
    $quit = Get-MenuControl 'Quit' ([ControlType]::Button)
    $quit.GetCurrentPattern([InvokePattern]::Pattern).Invoke()
    if (-not $client.WaitForExit(10000) -or $client.ExitCode -ne 0) {
        throw 'Menu failed to quit cleanly'
    }
    Write-Output 'UI Automation checkbox, slider, state changes and quit passed'
} finally {
    if (-not $client.HasExited) { $client.Kill() }
    $client.Dispose()
}
