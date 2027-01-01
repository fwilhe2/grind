# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later

# logon.ps1 of `windows-vm.sh run`: runs the folder's run.ps1 with the disk whose files go back to
# the host, says over the serial port what it said, and shuts Windows down.

$com = [System.IO.Ports.SerialPort]::new("COM1")
$com.Open()
try {
    $ErrorActionPreference = "Stop"
    while (-not (Get-Process explorer -ErrorAction SilentlyContinue)) { Start-Sleep -Milliseconds 200 }
    $out = Get-Volume -FileSystemLabel GRINDOUT
    & $PSScriptRoot\files\run.ps1 -Out "$($out.DriveLetter):\" *>&1 | ForEach-Object { $com.WriteLine("$_") }
    $com.WriteLine("finished")
} catch {
    $com.WriteLine("failed: $_ $($_.ScriptStackTrace)")
}
$com.Close()
shutdown /s /t 0
