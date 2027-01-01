# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later

# The installation's last step: a Windows that logs on by itself and runs the logon.ps1 of
# whatever CD is in it. What a start does is on that CD, so changing it needs no new installation.

$ErrorActionPreference = "Stop"
$com = [System.IO.Ports.SerialPort]::new("COM1")
$com.Open()
trap { $com.WriteLine("failed: $_"); $com.Close(); exit 1 }

function Set-Value([string] $key, [string] $name, $value) {
    if (-not (Test-Path $key)) { New-Item -Force $key | Out-Null }
    Set-ItemProperty $key $name $value
}

$winlogon = "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon"
Set-Value $winlogon AutoAdminLogon "1"
Set-Value $winlogon DefaultUserName "grind"
Set-Value $winlogon DefaultPassword ""
Remove-ItemProperty $winlogon AutoLogonCount -ErrorAction SilentlyContinue

# Nothing that would cover the window: updates for a machine that is thrown away, the question
# about a new network, "finish setting up your device", notifications. The screen stays on.
Set-Value "HKLM:\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU" NoAutoUpdate 1
New-Item -Force "HKLM:\SYSTEM\CurrentControlSet\Control\Network\NewNetworkWindowOff" | Out-Null
Set-Value "HKCU:\Software\Microsoft\Windows\CurrentVersion\UserProfileEngagement" ScoobeSystemSettingEnabled 0
Set-Value "HKCU:\Software\Microsoft\Windows\CurrentVersion\PushNotifications" ToastEnabled 0
powercfg /change monitor-timeout-ac 0
powercfg /change standby-timeout-ac 0
powercfg /hibernate off

New-Item -ItemType Directory -Force C:\grind | Out-Null
Set-Content C:\grind\logon.ps1 @'
foreach ($drive in [System.IO.DriveInfo]::GetDrives()) {
    $script = Join-Path $drive.Name "logon.ps1"
    if ($drive.DriveType -eq "CDRom" -and (Test-Path $script)) { & $script }
}
'@
# Through a script host, since PowerShell shows its console before it can hide it.
Set-Content C:\grind\logon.vbs 'CreateObject("WScript.Shell").Run "powershell -NoProfile -ExecutionPolicy Bypass -File C:\grind\logon.ps1", 0'
$action = New-ScheduledTaskAction -Execute wscript.exe -Argument C:\grind\logon.vbs
$person = New-ScheduledTaskPrincipal -UserId grind -LogonType Interactive
Register-ScheduledTask -TaskName grind -Action $action -Principal $person `
    -Trigger (New-ScheduledTaskTrigger -AtLogOn) | Out-Null

$com.WriteLine("finished")
$com.Close()
shutdown /s /t 0
