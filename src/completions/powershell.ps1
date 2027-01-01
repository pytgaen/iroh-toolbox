# iroh-toolbox completion for PowerShell. Load it from $PROFILE:
#   iroh-toolbox setup completion powershell | Out-String | Invoke-Expression
Register-ArgumentCompleter -Native -CommandName '@BIN@' -ScriptBlock {
    param($wordToComplete, $commandAst, $cursorPosition)

    # The words before the cursor, as typed: nothing in them is evaluated.
    $words = @()
    $current = ''
    foreach ($element in $commandAst.CommandElements) {
        $start = $element.Extent.StartOffset
        if ($start -ge $cursorPosition) { break }
        if ($element -is [System.Management.Automation.Language.StringConstantExpressionAst]) {
            $text = $element.Value
        } else {
            $text = $element.Extent.Text
        }
        if ($element.Extent.EndOffset -ge $cursorPosition) {
            $length = $cursorPosition - $start
            if ($length -lt $element.Extent.Text.Length) {
                $text = $element.Extent.Text.Substring(0, $length)
            }
            $current = $text
        } else {
            $words += $text
        }
    }
    # PowerShell replaces $wordToComplete: in a list, its last item only.
    $kept = ''
    if ($current.EndsWith($wordToComplete, [System.StringComparison]::Ordinal)) {
        $kept = $current.Substring(0, $current.Length - $wordToComplete.Length)
    }
    # The leading dot keeps an empty word, which Windows PowerShell would drop.
    $words += ".$current"

    $previous = $env:@VAR@
    $env:@VAR@ = 'powershell'
    try {
        $candidates = @(& @COMPLETER@ -- @words 2>$null)
    } finally {
        $env:@VAR@ = $previous
    }
    foreach ($candidate in $candidates) {
        $value, $help = $candidate -split "`t", 2
        if (-not $help) { $help = $value }
        if ($value.StartsWith($kept, [System.StringComparison]::Ordinal)) {
            $value = $value.Substring($kept.Length)
        }
        $inserted = $value
        if ($value -match '[\s''"`$&;|<>(){}@#]') {
            $inserted = "'" + ($value -replace "'", "''") + "'"
        }
        [System.Management.Automation.CompletionResult]::new($inserted, $value, 'ParameterValue', $help)
    }
}
