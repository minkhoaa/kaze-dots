_kaze_greet() {
    add-zsh-hook -d precmd _kaze_greet
    if [[ -n "${KAZE_GREETED:-}" ]] || [[ "${KAZE_GREET:-1}" == "0" ]]; then
        return 0
    fi
    export KAZE_GREETED=1
    if [[ ! -t 0 || ! -t 1 ]] || [[ "${TERM:-}" != foot* ]] || [[ -n "${NVIM:-}${VIM:-}${VSCODE_INJECTION:-}" ]]; then
        return 0
    fi
    if ! (( $+commands[fastfetch] )); then
        return 0
    fi
    local _kaze_cols="${COLUMNS:-80}"
    local _kaze_lines="${LINES:-24}"
    if (( _kaze_cols >= 94 && _kaze_lines >= 22 )); then
        fastfetch
        print ""
    elif (( _kaze_cols >= 66 && _kaze_lines >= 18 )); then
        fastfetch --logo-type small
        print ""
    elif (( _kaze_cols >= 48 && _kaze_lines >= 14 )); then
        fastfetch --logo none
        print ""
    fi
    unset _kaze_cols _kaze_lines
}

if [[ -t 0 && -t 1 ]] && [[ "${TERM:-}" == foot* ]] && [[ -z "${KAZE_GREETED:-}" ]]; then
    autoload -Uz add-zsh-hook
    add-zsh-hook precmd _kaze_greet
fi
