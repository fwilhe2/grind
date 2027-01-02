# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later

# run.ps1 of `screenshots.sh --windows`: grind's real window, with its title bar, over each
# document, light and dark, at the size of the GTK shells' pictures; the tape's are taller, since
# its dialog is. It sets the user's theme,
# so it is for a Windows that is thrown away.

param([Parameter(Mandatory)] [string] $Out)

$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public struct Rect { public int Left, Top, Right, Bottom; }
public static class Native {
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr window, int x, int y, int w, int h, bool paint);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int how);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern bool SetCaretBlinkTime(uint milliseconds);
    [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr window, int what, out Rect rect, int size);
    // Where the window is drawn: GetWindowRect counts the invisible edge it is resized by.
    public static Rect Frame(IntPtr window) {
        Rect rect;
        if (DwmGetWindowAttribute(window, 9, out rect, 16) != 0) throw new Exception("no frame");
        return rect;
    }
}
'@

$width, $height = 1024, 682
$work = Join-Path $env:TEMP photograph
New-Item -ItemType Directory -Force $work | Out-Null
Copy-Item $PSScriptRoot\* $work
Get-ChildItem $work -File | ForEach-Object { $_.IsReadOnly = $false }
$env:GRIND_LOCALE = "none"
$env:GRIND_LANGUAGE = "en"

# A caret that blinks is in one picture and not in the next; this one stays on for ten minutes.
[Native]::SetCaretBlinkTime(600000) | Out-Null

# The window over the document, once the steps have been played into it.
function Save-Photograph([string] $name, [string] $document, [string[]] $steps, [int] $height = $height) {
    $ready = Join-Path $work ready.bmp
    Remove-Item $ready -ErrorAction SilentlyContinue
    # The first wait is for the window to get its size, the last for its picture to be taken.
    # Written by .NET, since Set-Content has no UTF-8 without a byte order mark.
    [System.IO.File]::WriteAllLines("$work\play.drive",
        [string[]] (@("wait 3") + $steps + @("wait 1", "snap ready", "wait 60")))
    $program = Start-Process $work\grind-win32.exe -PassThru -RedirectStandardError $work\said.txt -ArgumentList `
        "`"$work\$document`" --drive `"$work\play.drive`" --out `"$work`""
    while ($program.MainWindowHandle -eq 0) {
        if ($program.HasExited) { throw "${name}: $(Get-Content $work\said.txt)" }
        Start-Sleep -Milliseconds 50
        $program.Refresh()
    }
    $window = $program.MainWindowHandle
    Start-Sleep -Milliseconds 500
    $outer = New-Object Rect
    [Native]::ShowWindow($window, 9) | Out-Null
    [Native]::MoveWindow($window, 0, 0, $width, $height, $true) | Out-Null
    [Native]::GetWindowRect($window, [ref] $outer) | Out-Null
    $drawn = [Native]::Frame($window)
    [Native]::MoveWindow($window, $outer.Left - $drawn.Left, $outer.Top - $drawn.Top,
        2 * $width - ($drawn.Right - $drawn.Left), 2 * $height - ($drawn.Bottom - $drawn.Top), $true) | Out-Null
    [Native]::SetCursorPos(9999, 9999) | Out-Null

    $end = (Get-Date).AddSeconds(60)
    while (-not (Test-Path $ready)) {
        if ($program.HasExited) { throw "${name}: $(Get-Content $work\said.txt)" }
        if ((Get-Date) -gt $end) { throw "${name}: the window never got there" }
        Start-Sleep -Milliseconds 100
    }
    $drawn = [Native]::Frame($window)
    if ($drawn.Right - $drawn.Left -ne $width -or $drawn.Bottom - $drawn.Top -ne $height) {
        throw "${name}: the window is $($drawn.Right - $drawn.Left) x $($drawn.Bottom - $drawn.Top)"
    }
    $picture = New-Object System.Drawing.Bitmap $width, $height
    $canvas = [System.Drawing.Graphics]::FromImage($picture)
    $canvas.CopyFromScreen($drawn.Left, $drawn.Top, 0, 0, $picture.Size)
    $picture.Save((Join-Path $Out "$name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
    $canvas.Dispose()
    $picture.Dispose()
    $program.Kill()
    $program.WaitForExit()
    "photographed $name"
}

$tape = @("menu Tools/Scratch Calculator$([char]0x2026)")
foreach ($line in Get-Content $work\quote.txt) { $tape += "type $line", "key return" }

Add-Type -AssemblyName System.Windows.Forms
$screen = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
if ($screen.Width -lt $width -or $screen.Height -lt $height) { throw "the screen is too small: $screen" }
$themes = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"
foreach ($scheme in Get-Content $work\schemes.txt) {
    $dark = if ($scheme -eq "dark") { "-dark" } else { "" }
    foreach ($key in "AppsUseLightTheme", "SystemUsesLightTheme") {
        Set-ItemProperty $themes $key ([int] ($dark -eq "")) -Type DWord
    }
    Save-Photograph "sheet$dark" invoices.fods @()
    Save-Photograph "text$dark" brief.fodt @()
    Save-Photograph "tape$dark" invoices.fods $tape $screen.Height
    Save-Photograph "tape-sheet$dark" quote.fods @()
}
