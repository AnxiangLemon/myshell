# Passed to the new, interactive PowerShell process. Never write to the user's profile.
$global:__myshellPrompt = $function:prompt
$global:__myshellCustom = [bool]$global:__myshellPrompt.File -or ($global:__myshellPrompt.ToString() -notmatch 'executionContext.SessionState.Path.CurrentLocation')
function global:prompt {
    # Even an assignment resets $? on both PowerShell hosts. Invoke the
    # original prompt in the first expression, before writing the OSC marker.
    if ($global:__myshellCustom) {
        $previous, $custom = $global:LASTEXITCODE, (& $global:__myshellPrompt)
    } else {
        $ok = $?
        $previous = $global:LASTEXITCODE
    }
    $location = $executionContext.SessionState.Path.CurrentFileSystemLocation
    $esc = [char]27
    [Console]::Write(("{0}]9;9;{1}{2}" -f $esc, $location.ProviderPath, [char]7))
    if ($global:__myshellCustom) {
        $custom
    } else {
        $path = $executionContext.SessionState.Path.CurrentLocation.Path
        if ($path -eq $HOME) { $path = '~' }
        elseif ($path.StartsWith(($HOME + '\'), [StringComparison]::OrdinalIgnoreCase)) {
            $path = '~' + $path.Substring($HOME.Length)
        }
        $color = if ($ok) { '32' } else { '31' }
        "{0}[36m{1}{0}[0m {0}[{2}m>{0}[0m " -f $esc, $path, $color
    }
    $global:LASTEXITCODE = $previous
}

# Type-ahead can be consumed by the previous command or accepted as a new
# line. Report lines actually returned by the existing interactive reader.
if ($function:PSConsoleHostReadLine) {
    $global:__myshellReadLine = $function:PSConsoleHostReadLine
    function global:PSConsoleHostReadLine {
        $line = & $global:__myshellReadLine @args
        if ($line) {
            [Console]::Write(("{0}]9;9;myshell-exec{1}" -f [char]27, [char]7))
        }
        $line
    }
}
