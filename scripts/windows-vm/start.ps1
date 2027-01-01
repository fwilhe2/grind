# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later

# logon.ps1 of `windows-vm.sh start`: installs what the CD carries as a person would, and puts the
# sample documents on the desktop.

$ErrorActionPreference = "Stop"
$com = [System.IO.Ports.SerialPort]::new("COM1")
$com.Open()
trap { $com.WriteLine("failed: $_"); $com.Close(); exit 1 }

Get-ChildItem $PSScriptRoot\samples | Copy-Item -Destination ([Environment]::GetFolderPath("Desktop"))
Get-ChildItem $PSScriptRoot\samples | ForEach-Object {
    (Get-Item (Join-Path ([Environment]::GetFolderPath("Desktop")) $_.Name)).IsReadOnly = $false
}

foreach ($program in Get-ChildItem $PSScriptRoot\program) {
    if ($program.Extension -eq ".msi") {
        $done = Start-Process msiexec -ArgumentList "/i `"$($program.FullName)`" /passive" -Wait -PassThru
    } else {
        $folder = Join-Path $env:LOCALAPPDATA "Programs\Grind"
        New-Item -ItemType Directory -Force $folder | Out-Null
        $exe = Join-Path $folder grind-win32.exe
        Copy-Item $program.FullName $exe
        (Get-Item $exe).IsReadOnly = $false
        $done = Start-Process $exe -ArgumentList "--register --quiet" -Wait -PassThru
    }
    if ($done.ExitCode -ne 0) { throw "$($program.Name) ended with $($done.ExitCode)" }
}
$com.WriteLine("finished")
$com.Close()
