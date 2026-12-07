if (( $+commands[starship] )); then
    eval "$(starship init zsh)"
else
    autoload -Uz vcs_info add-zsh-hook
    setopt PROMPT_SUBST
    zstyle ':vcs_info:*' enable git
    zstyle ':vcs_info:git:*' formats ' %F{magenta}%b%f'
    zstyle ':vcs_info:git:*' actionformats ' %F{magenta}%b%f %F{yellow}(%a)%f'
    add-zsh-hook precmd vcs_info

    PROMPT='%B%F{blue}%~%f%b${vcs_info_msg_0_} %(?.%B%F{green}>%f%b.%B%F{red}>%f%b) '
    RPROMPT='%(?..%B%F{red}[exit %?]%f%b)'
fi
