# iroh-toolbox completion for Bash. Load it from ~/.bashrc:
#   source <(iroh-toolbox setup completion bash)
_iroh_toolbox_complete() {
    local line=${COMP_LINE:0:COMP_POINT}
    local i word gap before quoted="" candidate escaped candidates
    local special=$'[][ \t\'"\\\\$`&;|<>(){}*?!#~^]'
    local -a words
    words=()
    COMPREPLY=()
    # Bash splits peer:NAME and --option=VALUE. Join their parts again; the line
    # tells them from words that a space separates.
    for ((i = 0; i <= COMP_CWORD; i++)); do
        gap=${line%%[![:space:]]*}
        line=${line#"$gap"}
        if ((i == COMP_CWORD)); then word=$line; else word=${COMP_WORDS[i]}; fi
        line=${line#"$word"}
        if ((i > 0)) && [[ -z $gap ]]; then
            words[${#words[@]} - 1]+=$word
        else
            words+=("$word")
        fi
    done
    # Bash replaces $2, the end of the word: what comes before stays as typed.
    word=${words[${#words[@]} - 1]}
    before=${word%"$2"}
    if [[ $before == *[\"\'] ]]; then quoted=1; fi
    before=${before//[\"\']/}
    candidates=$(
        @VAR@=bash _CLAP_IFS=$'\n' _CLAP_COMPLETE_INDEX=$((${#words[@]} - 1)) \
            @COMPLETER@ -- "${words[@]}" 2>/dev/null
    ) || return 0
    while IFS= read -r candidate; do
        candidate=${candidate#"$before"}
        [[ -n $candidate ]] || continue
        # Outside quotes, escape what the shell would interpret, except a leading ~/.
        if [[ -z $quoted && ${candidate#"~/"} == *$special* ]]; then
            printf -v escaped %q "${candidate#"~/"}"
            if [[ $candidate == "~/"* ]]; then escaped="~/$escaped"; fi
            candidate=$escaped
        fi
        COMPREPLY+=("$candidate")
    done <<<"$candidates"
    # A finished word is followed by a space, unless it can go on.
    if ((${#COMPREPLY[@]} == 1)) && [[ ${COMPREPLY[0]} != *[/=:] ]]; then
        # Bash 3.2 has no compopt.
        if ! compopt +o nospace 2>/dev/null && [[ -z $quoted ]]; then
            COMPREPLY[0]+=" "
        fi
    fi
    return 0
}
if ! complete -o nospace -o bashdefault -o nosort -F _iroh_toolbox_complete @BIN@ 2>/dev/null; then
    complete -o nospace -o bashdefault -F _iroh_toolbox_complete @BIN@
fi
