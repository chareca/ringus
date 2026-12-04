# Install Ringus for this user on Windows, without administrator permissions:
#   irm https://github.com/chareca/ringus/releases/latest/download/install.ps1 | iex
# Options: download the file, then run: .\install.ps1 -All, or -Without markitdown, or -From <folder with the files>.
param([switch]$All, [ValidateSet('markitdown')][string[]]$Without, [string]$From)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue' # The progress bar makes downloads slow.

if (-not $All -and -not $Without -and [Environment]::UserInteractive -and -not [Console]::IsInputRedirected) {
    $answer = Read-Host 'Install markitdown (PDF, Word, Excel and PowerPoint to Markdown, 139 MB)? [Y/n]'
    if ($answer -like 'n*') { $Without = 'markitdown' }
}

if (Get-Process ringus -ErrorAction SilentlyContinue) { throw 'Close Ringus first.' }
$tmp = (New-Item -ItemType Directory (Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid()))).FullName
$app = Join-Path $env:LOCALAPPDATA 'Programs\Ringus'

function Get-Part($name) {
    if ($From) { Copy-Item (Join-Path $From $name) $tmp }
    else { Invoke-WebRequest -UseBasicParsing "https://github.com/chareca/ringus/releases/latest/download/$name" -OutFile "$tmp\$name" }
}

try {
    Get-Part 'SHA256SUMS'
    $parts = @('ringus-windows-x64.tar.gz')
    if ($Without -notcontains 'markitdown') { $parts += 'markitdown-windows-x64.tar.gz' }
    foreach ($part in $parts) {
        Get-Part $part
        $sum = (Get-FileHash "$tmp\$part" -Algorithm SHA256).Hash.ToLower()
        if ((Get-Content "$tmp\SHA256SUMS") -notcontains "$sum  $part") { throw "The SHA-256 of $part is not correct." }
    }
    if (Test-Path $app) { Remove-Item -Recurse -Force $app }
    New-Item -ItemType Directory "$app\bin" | Out-Null
    foreach ($part in $parts) {
        # The tar program of Windows. Git has a different one, which does not accept these paths.
        & "$env:SystemRoot\System32\tar.exe" -xzf "$tmp\$part" -C $app
        if ($LASTEXITCODE) { throw "Cannot extract $part." }
    }
} finally { Remove-Item -Recurse -Force $tmp }

# ringus.exe has windows. ringus-cli.exe is for the terminal.
Set-Content "$app\bin\ringus.cmd" '@"%~dp0..\ringus-cli.exe" %*'
# Read and write the registry value: [Environment] replaces the variables (%NAME%) in the other folders of the PATH.
$key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
$path = $key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
if (($path -split ';') -notcontains "$app\bin") {
    $kind = if ($key.GetValueNames() -contains 'Path') { $key.GetValueKind('Path') } else { 'ExpandString' }
    $key.SetValue('Path', "$path;$app\bin".TrimStart(';'), $kind)
    # Tells the open programs that the variables changed.
    [Environment]::SetEnvironmentVariable('RINGUS_INSTALL', $null, 'User')
}
$key.Close()
$link = (New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path ([Environment]::GetFolderPath('Programs')) 'Ringus.lnk'))
$link.TargetPath = "$app\ringus.exe"
$link.Save()
Write-Host 'Ringus is installed. Open a new terminal to use the command "ringus".'
