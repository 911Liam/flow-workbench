#requires -Version 7.0
param([string]$FlowInstallDir)

$ErrorActionPreference = 'Stop'
Push-Location -LiteralPath $PSScriptRoot
try {
    $metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw 'Cannot read Cargo package metadata.' }
    $package = $metadata.packages | Where-Object name -eq 'flow-app-workbench'
    $version = $package.version
    $target = 'x86_64-pc-windows-msvc'
    $manifestText = [IO.File]::ReadAllText("$PSScriptRoot/plugin.json.in").Replace('@VERSION@', $version)
    $manifest = $manifestText | ConvertFrom-Json
    $exeName = "FlowAppWorkbench.Web.$version.exe"

    cargo build --locked --release --target $target
    if ($LASTEXITCODE -ne 0) { throw 'Rust build failed.' }
    $adapterArgs = @('build', './adapter/Flow.Launcher.Plugin.AppWorkbench.csproj', '-c', 'Release', "-p:Version=$version")
    if ($FlowInstallDir) { $adapterArgs += "-p:FlowInstallDir=$FlowInstallDir" }
    dotnet @adapterArgs
    if ($LASTEXITCODE -ne 0) { throw 'Adapter build failed.' }

    $files = @{
        $exeName = Join-Path $metadata.target_directory "$target/release/flow-app-workbench.exe"
        $manifest.ExecuteFileName = Join-Path $PSScriptRoot "adapter/bin/Release/net10.0/$($manifest.ExecuteFileName)"
        $manifest.IcoPath = Join-Path $PSScriptRoot $manifest.IcoPath
    }
    $dist = [IO.Directory]::CreateDirectory("$PSScriptRoot/dist").FullName
    $archivePath = Join-Path $dist "FlowAppWorkbench-$version-win-x64.zip"
    $temporary = Join-Path $dist "package-$([guid]::NewGuid()).tmp"
    try {
        $zip = [IO.Compression.ZipFile]::Open($temporary, 'Create')
        try {
            foreach ($file in $files.GetEnumerator()) {
                [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $file.Value, "FlowAppWorkbench/$($file.Key)")
            }
            $writer = [IO.StreamWriter]::new($zip.CreateEntry('FlowAppWorkbench/plugin.json').Open())
            try { $writer.Write($manifestText) } finally { $writer.Dispose() }
        } finally { $zip.Dispose() }

        $zip = [IO.Compression.ZipFile]::OpenRead($temporary)
        try {
            $reader = [IO.StreamReader]::new($zip.GetEntry('FlowAppWorkbench/plugin.json').Open())
            try { $packed = $reader.ReadToEnd() | ConvertFrom-Json } finally { $reader.Dispose() }
            if ($packed.Version -ne $version) { throw 'Packed manifest version mismatch.' }
            foreach ($name in $packed.ExecuteFileName, $packed.IcoPath, "FlowAppWorkbench.Web.$($packed.Version).exe") {
                $entry = $zip.GetEntry("FlowAppWorkbench/$name")
                if (!$entry -or !$entry.Length) { throw "Missing or empty package file: $name" }
            }
        } finally { $zip.Dispose() }
        [IO.File]::Move($temporary, $archivePath, $true)
        Write-Output $archivePath
    } finally {
        if (Test-Path -LiteralPath $temporary) { Remove-Item -LiteralPath $temporary }
    }
} finally { Pop-Location }
