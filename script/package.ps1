param(
    [switch] $Zip,
    [string] $OutputDirectory = (Join-Path (Split-Path -Parent $PSScriptRoot) 'dist\myshell')
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$output = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
$output = [IO.Path]::GetFullPath($output).TrimEnd('\', '/')
if (!$output -or $output -eq [IO.Path]::GetPathRoot($output).TrimEnd('\', '/')) {
    throw 'Use a dedicated directory for the portable package.'
}

function Assert-PackageFile([string] $Path) {
    if (Test-Path -LiteralPath $Path -PathType Container) {
        throw "Expected a file, found a directory at $Path"
    }
    for ($part = $Path; $part; $part = Split-Path -Parent $part) {
        $item = Get-Item -LiteralPath $part -Force -ErrorAction SilentlyContinue
        if ($item -and ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Package paths must not cross links or junctions at $part"
        }
    }
}

# A portable directory may already contain a private workspace. Only include
# files from the manifest, and keep an existing archive intact on failure.
function New-PortableArchive([string] $Path, [string] $Directory, [string[]] $Entries) {
    Add-Type -AssemblyName System.IO.Compression
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    Assert-PackageFile $Path
    $temporary = "$Path.$([guid]::NewGuid().ToString('N')).tmp"
    try {
        $archive = [IO.Compression.ZipFile]::Open($temporary, [IO.Compression.ZipArchiveMode]::Create)
        try {
            foreach ($name in $Entries) {
                [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
                    $archive, (Join-Path $Directory $name), $name, [IO.Compression.CompressionLevel]::Optimal
                )
            }
        } finally {
            $archive.Dispose()
        }
        if (Test-Path -LiteralPath $Path -PathType Leaf) {
            [IO.File]::Replace($temporary, $Path, [System.Management.Automation.Language.NullString]::Value)
        } else {
            [IO.File]::Move($temporary, $Path)
        }
    } finally {
        if (Test-Path -LiteralPath $temporary -PathType Leaf) {
            Remove-Item -LiteralPath $temporary
        }
    }
}

Push-Location -LiteralPath $root
try {
    $target = $env:CARGO_BUILD_TARGET
    if (!$target) { $target = ((& rustc -vV) -match '^host: ')[0].Substring(6) }
    $architecture = switch ($target) {
        'x86_64-pc-windows-msvc' { 'x64' }
        'aarch64-pc-windows-msvc' { 'arm64' }
        default { throw "Unsupported Windows target $target" }
    }
    $metadata = & cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
    if ($LASTEXITCODE -or !$metadata.target_directory) { throw 'Could not locate Cargo output.' }
    $release = Join-Path $metadata.target_directory "$target\release"
    $about = Join-Path $root 'target\native-tools\bin\cargo-about.exe'
    if (!(Test-Path -LiteralPath $about -PathType Leaf)) {
        $about = (Get-Command cargo-about.exe -CommandType Application -ErrorAction SilentlyContinue).Source
    }
    if (!$about) {
        throw 'Install cargo-about with cargo install cargo-about --version 0.8.4 --locked --root target/native-tools'
    }

    # The pinned Cargo can strip host paths from file!() and panic locations.
    # Keep this package-only option out of the manifest for older Cargo builds.
    & cargo build --locked --release --target $target --config "profile.release.trim-paths='all'"
    if ($LASTEXITCODE) { throw 'Release build failed.' }
    $notices = Join-Path $release 'THIRD_PARTY_LICENSES.txt'
    & $about generate --locked --fail --target $target -c script/license-config.toml -o $notices script/license-notices.hbs
    if ($LASTEXITCODE) { throw 'Could not generate dependency notices.' }

    $files = [ordered]@{
        'myshell.exe' = Join-Path $release 'myshell.exe'
        'LICENSE-AGPL' = Join-Path $root 'LICENSE-AGPL'
        'LICENSE-MIT' = Join-Path $root 'LICENSE-MIT'
        'resources/THIRD_PARTY_LICENSES.txt' = $notices
    }
    foreach ($entry in $files.GetEnumerator()) {
        $path = Join-Path $output $entry.Key
        Assert-PackageFile $path
        if ($path -eq $entry.Value -or !(Test-Path -LiteralPath $entry.Value -PathType Leaf)) {
            throw "Invalid package source or destination for $($entry.Key)"
        }
    }
    foreach ($entry in $files.GetEnumerator()) {
        $path = Join-Path $output $entry.Key
        [void][IO.Directory]::CreateDirectory((Split-Path -Parent $path))
        Copy-Item -LiteralPath $entry.Value -Destination $path -Force
    }
    $archivePath = $null
    if ($Zip) {
        $archivePath = "$output-$architecture.zip"
        New-PortableArchive -Path $archivePath -Directory $output -Entries $files.Keys
    }
    [pscustomobject]@{
        Executable = Join-Path $output 'myshell.exe'
        Archive = $archivePath
        Architecture = $architecture
    }
} finally {
    Pop-Location
}
