$ErrorActionPreference = 'Stop'
$dist = Join-Path $PSScriptRoot '..\..\dist\native'
$source = Join-Path $dist 'Clash Party Native'
$installers = @(Get-ChildItem -LiteralPath $dist -Filter '*-windows-x86_64-setup.exe')
if ($installers.Count -ne 1) { throw 'Expected exactly one installer' }
$setup = $installers[0].FullName
$version = $installers[0].VersionInfo.ProductVersion
$build = git -C $PSScriptRoot rev-list --count HEAD
if ($LASTEXITCODE -ne 0 -or $installers[0].VersionInfo.FileVersion -cne "$version.$build" -or
    $installers[0].Name -cne "clash-party-native-$version-windows-x86_64-setup.exe") {
    throw 'Installer name and version must match the release and Git build number'
}
$root = Join-Path $env:LOCALAPPDATA 'Programs\Clash Party NSH'
$app = Join-Path $root 'Clash Party Native'
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\org.mihomo-party.clash-party.native'
$shortcuts = 'Programs', 'DesktopDirectory' | ForEach-Object {
    Join-Path ([Environment]::GetFolderPath($_)) 'Clash Party NSH.lnk'
}

foreach ($path in @($root, $key) + $shortcuts) {
    if (Test-Path -LiteralPath $path) { throw "Test requires a clean Windows profile: $path already exists" }
}

function Invoke-Setup([string]$Path) {
    $process = Start-Process -FilePath $Path -ArgumentList '/S' -PassThru -Wait
    if ($process.ExitCode -ne 0) { throw "$Path exited with $($process.ExitCode)" }
}

# Silent mode must install the app without running it or the proxy.
Invoke-Setup $setup
if ((Get-ItemProperty -LiteralPath $key).DisplayVersion -cne "$version Build $build") { throw 'Wrong installed version' }
foreach ($shortcut in $shortcuts) {
    if (!(Test-Path -LiteralPath $shortcut)) { throw "Missing shortcut: $shortcut" }
}
Remove-Item -LiteralPath "$app\icon.ico"
Invoke-Setup $setup
$files = Get-ChildItem -LiteralPath $source -Recurse -File
if ((Get-ChildItem -LiteralPath $app -Recurse -File).Count -ne $files.Count) {
    throw 'Installed tree does not match the in-app update layout'
}
foreach ($file in $files) {
    $installed = Join-Path $app ([IO.Path]::GetRelativePath($source, $file.FullName))
    if ((Get-FileHash -LiteralPath $installed).Hash -ne (Get-FileHash -LiteralPath $file.FullName).Hash) {
        throw "Installer changed $installed"
    }
}

# Leave a synthetic user file among the binaries to guard against recursive removal.
$keep = Join-Path $app 'data-native\keep.txt'
New-Item -Path $keep -ItemType File -Value 'keep' -Force | Out-Null
Invoke-Setup "$root\Uninstall.exe"
if ((Get-Content -LiteralPath $keep -Raw) -cne 'keep') { throw 'Uninstaller removed user data' }
foreach ($path in @($key, "$app\clash-party-native.exe", "$app\resources", "$app\icon.ico") + $shortcuts) {
    if (Test-Path -LiteralPath $path) { throw "Uninstaller left $path" }
}
Write-Host "Verified installation, repair and removal of Clash Party NSH $version"
