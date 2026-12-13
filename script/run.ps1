param(
    [switch] $Release,
    [switch] $BuildOnly,
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]] $AppArgs
)

$ErrorActionPreference = 'Stop'
$command = if ($BuildOnly) { 'build' } else { 'run' }
$cargoArgs = @($command, '--locked')
if ($Release) { $cargoArgs += '--release' }
if (!$BuildOnly -and $AppArgs) {
    $cargoArgs += '--'
    $cargoArgs += $AppArgs
}

Push-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
try {
    & cargo @cargoArgs
    $code = $LASTEXITCODE
} finally {
    Pop-Location
}
exit $code
