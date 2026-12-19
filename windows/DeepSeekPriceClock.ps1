# DeepSeek Price Clock for Windows 11 - a tray icon, no window, no installer,
# no dependencies. Runs on the PowerShell 5.1 that ships with Windows.
#
# Run it:   powershell -NoProfile -ExecutionPolicy Bypass -File .\DeepSeekPriceClock.ps1
# Install:  powershell -NoProfile -ExecutionPolicy Bypass -File .\install.ps1
#
# Price rules ported from deepakness's extension
# https://github.com/deepakness/deepseek-price-clock (MIT (c) 2026 deepakness).

[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing

. (Join-Path $PSScriptRoot 'PriceClock.ps1')

# Captured here because event handlers do not always see $PSCommandPath.
$script:AppPath = $PSCommandPath
$script:Version = '1.3.0'

$PricingUrl = 'https://api-docs.deepseek.com/quick_start/pricing'
$UpdateApiUrl = 'https://api.github.com/repos/E4crypt3d/deepseek-price-clock/releases/latest'
$UpdateAssetUrl = 'https://github.com/E4crypt3d/deepseek-price-clock/releases/download/{0}/deepseek-price-clock-windows.zip'
$UpdateUserAgent = 'DeepSeekPriceClock/' + $script:Version
$UpdateIntervalSeconds = 86400
$OffColor = [System.Drawing.Color]::FromArgb(87, 227, 137)
$PeakColor = [System.Drawing.Color]::FromArgb(255, 123, 114)

# Only one clock per session, otherwise two timers fight over the same tray.
$mutex = New-Object System.Threading.Mutex($false, 'Local\DeepSeekPriceClock')
if (-not $mutex.WaitOne(0)) {
    exit
}

# A tray dot drawn in code, so the project ships no binary assets. Built once
# for each state: two icon handles for the life of the process, no leak.
function New-DotIcon {
    param([System.Drawing.Color]$Color)

    $size = 32
    $bitmap = New-Object System.Drawing.Bitmap $size, $size
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $graphics.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $graphics.Clear([System.Drawing.Color]::Transparent)

    $halo = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(70, $Color))
    $dot = New-Object System.Drawing.SolidBrush $Color
    try {
        $graphics.FillEllipse($halo, 2, 2, 28, 28)
        $graphics.FillEllipse($dot, 8, 8, 16, 16)
    }
    finally {
        $halo.Dispose()
        $dot.Dispose()
        $graphics.Dispose()
    }

    $handle = $bitmap.GetHicon()
    $icon = [System.Drawing.Icon]::FromHandle($handle)
    $bitmap.Dispose()
    $icon
}

$script:OffIcon = New-DotIcon $OffColor
$script:PeakIcon = New-DotIcon $PeakColor

# --- Context menu -----------------------------------------------------------

$menu = New-Object System.Windows.Forms.ContextMenuStrip
$menu.ShowImageMargin = $false

function New-InfoItem {
    param([string]$Text, [System.Windows.Forms.ToolStripItem]$Parent, [switch]$Bold)
    $item = New-Object System.Windows.Forms.ToolStripMenuItem $Text
    $item.Enabled = $false
    if ($Bold) {
        $item.Font = New-Object System.Drawing.Font($item.Font, [System.Drawing.FontStyle]::Bold)
    }
    $Parent.DropDownItems.Add($item) | Out-Null
    $item
}

$headerItem = New-Object System.Windows.Forms.ToolStripMenuItem 'Off-peak'
$headerItem.Font = New-Object System.Drawing.Font($headerItem.Font, [System.Drawing.FontStyle]::Bold)
$headerItem.ToolTipText = 'Click to check for updates'
$headerItem.add_Click({ Invoke-ManualUpdateCheck })
$menu.Items.Add($headerItem) | Out-Null

$countdownItem = New-Object System.Windows.Forms.ToolStripMenuItem 'Working out the schedule'
$countdownItem.Enabled = $false
$menu.Items.Add($countdownItem) | Out-Null

$menu.Items.Add((New-Object System.Windows.Forms.ToolStripSeparator)) | Out-Null

$switchesMenu = New-Object System.Windows.Forms.ToolStripMenuItem 'Next switches'
$script:SwitchItems = New-Object 'System.Collections.Generic.List[object]'
for ($i = 0; $i -lt 4; $i++) {
    $script:SwitchItems.Add((New-InfoItem -Text ' ' -Parent $switchesMenu))
}
$menu.Items.Add($switchesMenu) | Out-Null

$ratesMenu = New-Object System.Windows.Forms.ToolStripMenuItem 'Rates per 1M tokens'
New-InfoItem -Text 'model, input / cached input / output' -Parent $ratesMenu | Out-Null
foreach ($model in $script:Models) {
    New-InfoItem -Text $model.Name -Parent $ratesMenu -Bold | Out-Null
    New-InfoItem -Text ('  off   {0} / {1} / {2}' -f $model.Off[0], $model.Off[1], $model.Off[2]) -Parent $ratesMenu | Out-Null
    New-InfoItem -Text ('  peak  {0} / {1} / {2}' -f $model.Peak[0], $model.Peak[1], $model.Peak[2]) -Parent $ratesMenu | Out-Null
}
$menu.Items.Add($ratesMenu) | Out-Null

$menu.Items.Add((New-Object System.Windows.Forms.ToolStripSeparator)) | Out-Null

$pricingItem = New-Object System.Windows.Forms.ToolStripMenuItem 'Open pricing page'
$pricingItem.add_Click({ Start-Process $PricingUrl })
$menu.Items.Add($pricingItem) | Out-Null

$autostartItem = New-Object System.Windows.Forms.ToolStripMenuItem 'Start with Windows'
$autostartItem.Checked = Test-Autostart
$autostartItem.add_Click({
    if (Test-Autostart) {
        Remove-Autostart
        $autostartItem.Checked = $false
    }
    else {
        Set-Autostart -ScriptPath $script:AppPath
        $autostartItem.Checked = $true
    }
})
$menu.Items.Add($autostartItem) | Out-Null

$script:Notify = $true
$notifyItem = New-Object System.Windows.Forms.ToolStripMenuItem 'Notify when prices switch'
$notifyItem.Checked = $true
$notifyItem.add_Click({
    $script:Notify = -not $script:Notify
    $notifyItem.Checked = $script:Notify
})
$menu.Items.Add($notifyItem) | Out-Null

$menu.Items.Add((New-Object System.Windows.Forms.ToolStripSeparator)) | Out-Null

$exitItem = New-Object System.Windows.Forms.ToolStripMenuItem 'Exit'
$menu.Items.Add($exitItem) | Out-Null

# --- Tray icon --------------------------------------------------------------

$tray = New-Object System.Windows.Forms.NotifyIcon
$tray.Icon = $script:OffIcon
$tray.Text = 'DeepSeek price clock'
$tray.ContextMenuStrip = $menu
$tray.Visible = $true

$tray.add_MouseClick({
    param($sender, $eventArgs)
    if ($eventArgs.Button -eq [System.Windows.Forms.MouseButtons]::Left) {
        $menu.Show([System.Windows.Forms.Cursor]::Position)
    }
})

$exitItem.add_Click({
    $script:Timer.Stop()
    $tray.Visible = $false
    $tray.Dispose()
    [System.Windows.Forms.Application]::ExitThread()
})

# --- Updates ----------------------------------------------------------------
# The native exe updates itself; this fallback keeps its scripts current in
# the same way: a background GitHub release check once a day, plus a click on
# the headline row for an immediate check. The version lives on that row, so
# no menu space is added.

function Get-LastUpdateCheck {
    try {
        $value = Get-ItemProperty -LiteralPath 'HKCU:\Software\DeepSeekPriceClock' -Name 'LastUpdateCheck' -ErrorAction Stop
        return [int64]$value.LastUpdateCheck
    }
    catch {
        return 0
    }
}

function Set-LastUpdateCheck {
    try {
        $key = 'HKCU:\Software\DeepSeekPriceClock'
        if (-not (Test-Path -LiteralPath $key)) {
            New-Item -Path $key -Force | Out-Null
        }
        New-ItemProperty -LiteralPath $key -Name 'LastUpdateCheck' -Value ([int64]([DateTimeOffset]::UtcNow).ToUnixTimeSeconds()) -PropertyType DWord -Force | Out-Null
    }
    catch {
    }
}

function Test-UpdateDue {
    $now = [int64]([DateTimeOffset]::UtcNow).ToUnixTimeSeconds()
    $last = Get-LastUpdateCheck
    if ($last -le 0) { return $true }
    if ($last -gt ($now + 300)) { return $true }
    return (($now - $last) -ge $UpdateIntervalSeconds)
}

function Start-UpdateJob {
    if ($script:UpdateJob) { return }
    try {
        $script:UpdateJob = Start-Job -ScriptBlock {
            param($ApiUrl, $UserAgent)
            try {
                [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
                $release = Invoke-RestMethod -Uri $ApiUrl `
                    -UserAgent $UserAgent -Headers @{ 'Accept' = 'application/vnd.github+json' } `
                    -TimeoutSec 20
                [pscustomobject]@{ Tag = [string]$release.tag_name; Error = $null }
            }
            catch {
                [pscustomobject]@{ Tag = $null; Error = $_.Exception.Message }
            }
        } -ArgumentList $UpdateApiUrl, $UpdateUserAgent
    }
    catch {
        $script:UpdateJob = $null
    }
}

function Test-NewerVersion {
    param([string]$Tag)
    $latest = $Tag.TrimStart('v', 'V')
    try {
        return (([version]$latest) -gt ([version]$script:Version))
    }
    catch {
        return $false
    }
}

function Restart-Clock {
    $app = $script:AppPath.Replace("'", "''")
    $launcher = Join-Path $env:TEMP ('dsc-relaunch-' + $PID + '.ps1')
    $body = @"
Start-Sleep -Milliseconds 700
Start-Process -FilePath 'powershell.exe' -WindowStyle Hidden -ArgumentList @('-NoProfile','-WindowStyle','Hidden','-ExecutionPolicy','Bypass','-File', ('"' + '$app' + '"'))
Remove-Item -LiteralPath '$launcher' -Force -ErrorAction SilentlyContinue
"@
    Set-Content -LiteralPath $launcher -Value $body -Encoding UTF8
    Start-Process -FilePath 'powershell.exe' -WindowStyle Hidden -ArgumentList @(
        '-NoProfile', '-WindowStyle', 'Hidden', '-ExecutionPolicy', 'Bypass', '-File', ('"' + $launcher + '"')
    )
    if ($script:Timer) { $script:Timer.Stop() }
    $tray.Visible = $false
    $tray.Dispose()
    [System.Windows.Forms.Application]::ExitThread()
}

function Install-Update {
    param([string]$Tag)
    $zip = Join-Path $env:TEMP ('dsc-update-' + $PID + '.zip')
    $dir = Join-Path $env:TEMP ('dsc-update-' + $PID)
    try {
        [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
        Invoke-WebRequest -Uri ($UpdateAssetUrl -f $Tag) -OutFile $zip `
            -UserAgent $UpdateUserAgent -TimeoutSec 60
        if ((Get-Item -LiteralPath $zip).Length -lt 1024) { throw 'download was empty' }
        if (Test-Path -LiteralPath $dir) { Remove-Item -LiteralPath $dir -Recurse -Force }
        Expand-Archive -LiteralPath $zip -DestinationPath $dir -Force
        $source = Join-Path $dir 'windows'
        if (-not (Test-Path -LiteralPath (Join-Path $source 'DeepSeekPriceClock.ps1'))) {
            throw 'update archive did not contain the clock scripts'
        }
        Get-ChildItem -LiteralPath $source -Filter '*.ps1' | ForEach-Object {
            Copy-Item -LiteralPath $_.FullName -Destination (Join-Path $PSScriptRoot $_.Name) -Force
        }
        $tests = Join-Path $source 'tests'
        $localTests = Join-Path $PSScriptRoot 'tests'
        if ((Test-Path -LiteralPath $tests) -and (Test-Path -LiteralPath $localTests)) {
            Get-ChildItem -LiteralPath $tests -Filter '*.ps1' | ForEach-Object {
                Copy-Item -LiteralPath $_.FullName -Destination (Join-Path $localTests $_.Name) -Force
            }
        }
        Set-LastUpdateCheck
        Restart-Clock
        return $true
    }
    catch {
        if ($script:UpdateManual) {
            $tray.ShowBalloonTip(4000, 'DeepSeek Price Clock', ('Update failed: ' + $_.Exception.Message), [System.Windows.Forms.ToolTipIcon]::Warning)
        }
        return $false
    }
    finally {
        Remove-Item -LiteralPath $zip -Force -ErrorAction SilentlyContinue
        Remove-Item -LiteralPath $dir -Recurse -Force -ErrorAction SilentlyContinue
    }
}

function Invoke-ManualUpdateCheck {
    if ($script:UpdateManual) { return }
    $script:UpdateManual = $true
    $tray.ShowBalloonTip(3000, 'DeepSeek Price Clock', ('Checking for updates (v' + $script:Version + ')...'), [System.Windows.Forms.ToolTipIcon]::Info)
    try {
        [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
        $release = Invoke-RestMethod -Uri $UpdateApiUrl `
            -UserAgent $UpdateUserAgent -Headers @{ 'Accept' = 'application/vnd.github+json' } `
            -TimeoutSec 20
        $tag = [string]$release.tag_name
        Set-LastUpdateCheck
        if ($tag -and (Test-NewerVersion $tag)) {
            if (-not (Install-Update $tag)) {
                $script:UpdateManual = $false
            }
            return
        }
        $tray.ShowBalloonTip(4000, 'DeepSeek Price Clock', ('Up to date (v' + $script:Version + ')'), [System.Windows.Forms.ToolTipIcon]::Info)
    }
    catch {
        $tray.ShowBalloonTip(4000, 'DeepSeek Price Clock', 'Update check failed', [System.Windows.Forms.ToolTipIcon]::Warning)
    }
    $script:UpdateManual = $false
}

function Update-BackgroundCheck {
    if (-not $script:UpdateJob) {
        if (Test-UpdateDue) { Start-UpdateJob }
        return
    }
    if ($script:UpdateJob.State -ne 'Completed') { return }
    $result = $null
    try {
        $result = Receive-Job -Job $script:UpdateJob -ErrorAction SilentlyContinue | Select-Object -Last 1
    }
    catch {
        $result = $null
    }
    Remove-Job -Job $script:UpdateJob -Force -ErrorAction SilentlyContinue
    $script:UpdateJob = $null
    Set-LastUpdateCheck
    if ($result -and $result.Tag -and (Test-NewerVersion $result.Tag)) {
        Install-Update $result.Tag | Out-Null
    }
}

$script:UpdateJob = $null
$script:UpdateManual = $false

# --- Refresh ----------------------------------------------------------------

$script:LastKind = $null

function Update-Clock {
    $now = [DateTimeOffset]::UtcNow
    $kind = Get-PriceKind $now
    $status = Get-StatusText $kind
    # One window-list scan supplies both the current countdown and the four menu
    # rows; Get-NextSwitch used to scan the same schedule a second time.
    $switches = @(Get-NextSwitches -Time $now -Count 4)
    $next = $switches[0]
    $left = Format-Countdown ($next.Time - $now)

    $icon = if ($kind -eq 'peak') { $script:PeakIcon } else { $script:OffIcon }
    if (-not [object]::ReferenceEquals($tray.Icon, $icon)) {
        $tray.Icon = $icon
    }
    $headerItem.Text = '{0}  ·  v{1}' -f $status, $script:Version
    $countdownItem.Text = '{0} until {1}, {2} from now' -f $status, $next.Time.ToLocalTime().ToString('HH:mm'), $left

    $text = 'DeepSeek {0}, {1} left' -f $status.ToLowerInvariant(), $left
    if ($text.Length -gt 63) {
        $text = $text.Substring(0, 60) + '...'
    }
    $tray.Text = $text

    for ($i = 0; $i -lt $script:SwitchItems.Count; $i++) {
        $switch = $switches[$i]
        $script:SwitchItems[$i].Text = '{0} {1}, in {2}' -f `
            $switch.Time.ToLocalTime().ToString('HH:mm'),
            (Get-StatusText $switch.Kind).ToLowerInvariant(),
            (Format-Countdown ($switch.Time - $now))
    }

    if ($null -ne $script:LastKind -and $script:LastKind -ne $kind -and $script:Notify) {
        $flash = $script:Models[0]
        if ($kind -eq 'peak') {
            $title = 'Peak pricing started'
            $body = 'DeepSeek V4.1 Flash is now {0} in, {1} out per 1M tokens.' -f $flash.Peak[0], $flash.Peak[2]
        }
        else {
            $title = 'Off-peak pricing started'
            $body = 'DeepSeek V4.1 Flash is now {0} in, {1} out per 1M tokens.' -f $flash.Off[0], $flash.Off[2]
        }
        $tray.ShowBalloonTip(8000, $title, $body, [System.Windows.Forms.ToolTipIcon]::Info)
    }
    $script:LastKind = $kind

    # Adaptive interval: far from a flip this is still 20 s; near one it wakes
    # 50 ms after the flip rather than up to 20 s late.
    if ($script:Timer) {
        $delay = Get-RefreshDelayMs -Now $now -NextSwitch $next.Time
        if ($script:Timer.Interval -ne $delay) {
            $script:Timer.Interval = $delay
        }
    }
    Update-BackgroundCheck
}

$script:Timer = New-Object System.Windows.Forms.Timer
$script:Timer.Interval = 20000
$script:Timer.add_Tick({ Update-Clock })
$script:Timer.Start()

Update-Clock
[System.Windows.Forms.Application]::Run((New-Object System.Windows.Forms.ApplicationContext))
