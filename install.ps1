# Installs the latest Caliber release for the current user on Windows.
#
#   irm https://raw.githubusercontent.com/mattwhs2010/caliber/master/install.ps1 | iex
#
# Puts caliber.exe in %LOCALAPPDATA%\Programs\Caliber, adds a Start menu shortcut,
# and adds the folder to your user PATH so `caliber file.txt` works in a terminal.
# No administrator rights needed. Run it again to update.

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'  # Makes Invoke-WebRequest much faster.

if (-not [Environment]::Is64BitOperatingSystem) {
    throw 'Caliber needs 64-bit Windows.'
}

$repo = 'mattwhs2010/caliber'
$url = "https://github.com/$repo/releases/latest/download/caliber-windows-x86_64.zip"
$dest = Join-Path $env:LOCALAPPDATA 'Programs\Caliber'
$tmp = Join-Path ([IO.Path]::GetTempPath()) ("caliber-" + [guid]::NewGuid())

try {
    New-Item -ItemType Directory -Force -Path $tmp | Out-Null
    $zip = Join-Path $tmp 'caliber.zip'
    Write-Host "Downloading Caliber..."
    Invoke-WebRequest -Uri $url -OutFile $zip -UseBasicParsing
    Expand-Archive -Path $zip -DestinationPath $tmp -Force

    if (Get-Process -Name caliber -ErrorAction SilentlyContinue |
            Where-Object { $_.Path -like "$dest\*" }) {
        throw 'Caliber is running. Close it and run the installer again.'
    }
    New-Item -ItemType Directory -Force -Path $dest | Out-Null
    Copy-Item -Path (Join-Path $tmp 'caliber-windows-x86_64\*') -Destination $dest -Recurse -Force
    $exe = Join-Path $dest 'caliber.exe'

    # Start menu shortcut.
    $programs = [Environment]::GetFolderPath('Programs')
    $shell = New-Object -ComObject WScript.Shell
    $link = $shell.CreateShortcut((Join-Path $programs 'Caliber.lnk'))
    $link.TargetPath = $exe
    $link.WorkingDirectory = $dest
    $link.Description = 'Caliber text editor'
    $link.Save()

    # User PATH, so `caliber` works from a new terminal.
    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    $parts = @($userPath -split ';' | Where-Object { $_ })
    if ($parts -notcontains $dest) {
        [Environment]::SetEnvironmentVariable('Path', (($parts + $dest) -join ';'), 'User')
    }

    Write-Host ""
    Write-Host "Caliber is installed." -ForegroundColor Green
    Write-Host "  Open it from the Start menu, or run 'caliber' in a new terminal."
    Write-Host "  Installed to $dest"
}
finally {
    Remove-Item -Recurse -Force -Path $tmp -ErrorAction SilentlyContinue
}
