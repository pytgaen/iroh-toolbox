# iroh-toolbox completion for Zsh. Load it from ~/.zshrc, after compinit:
#   source <(iroh-toolbox setup completion zsh)
_iroh_toolbox_complete() {
    local candidate
    local -a candidates directories others
    candidates=("${(@f)$(
        @VAR@=zsh _CLAP_IFS=$'\n' _CLAP_COMPLETE_INDEX=$((CURRENT - 1)) \
            @COMPLETER@ -- "${(@)words[1,CURRENT]}" 2>/dev/null
    )}")
    # Keep a leading ~/ out of the completed text, where Zsh would escape it.
    if compset -P '\~/'; then
        candidates=("${(@)candidates#\~/}")
    fi
    # VALUE or VALUE:DESCRIPTION; a directory ends with / and has no description.
    for candidate in $candidates; do
        if [[ $candidate == */ ]]; then
            directories+=("${candidate%/}")
        else
            others+=("$candidate")
        fi
    done
    (($#directories)) && _describe -V 'values' directories -S / -r /
    (($#others)) && _describe -V 'values' others
}
compdef _iroh_toolbox_complete @BIN@
