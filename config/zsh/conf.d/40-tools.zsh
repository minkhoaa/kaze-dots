if (( $+commands[bat] )); then
    export BAT_THEME="ansi"
    export BAT_STYLE="numbers,changes,header"
    export MANPAGER="sh -c 'col -bx | bat -l man -p'"
    export MANROFFOPT="-c"
fi

if (( $+commands[fzf] )); then
    export FZF_DEFAULT_OPTS='--color=16,bg+:-1,fg+:4:bold,hl:5:bold,hl+:5:bold,info:8,prompt:4:bold,pointer:2:bold,marker:3:bold,spinner:6,header:8,border:8,gutter:-1 --height=45% --layout=reverse --border=sharp --info=inline-right --prompt="> " --pointer=">" --marker="+" --margin=1,0 --padding=0,1'
    if (( $+commands[fd] )); then
        export FZF_DEFAULT_COMMAND='fd --type f --hidden --follow --exclude .git'
        export FZF_CTRL_T_COMMAND="$FZF_DEFAULT_COMMAND"
        export FZF_ALT_C_COMMAND='fd --type d --hidden --follow --exclude .git'
    fi
    if (( $+commands[bat] )); then
        export FZF_CTRL_T_OPTS="--preview 'bat --color=always --style=numbers --line-range=:200 {}' --preview-window='right,55%,border-left'"
    fi
    if (( $+functions[_kaze_cache_source] )); then
        _kaze_cache_source fzf fzf fzf --zsh
    else
        source <(fzf --zsh)
    fi
fi

if (( $+commands[zoxide] )); then
    if (( $+functions[_kaze_cache_source] )); then
        _kaze_cache_source zoxide zoxide zoxide init zsh
    else
        eval "$(zoxide init zsh)"
    fi
fi

if (( $+commands[yazi] )); then
    function y() {
        local tmp="$(mktemp -t "yazi-cwd.XXXXXX")" cwd
        yazi "$@" --cwd-file="$tmp"
        if cwd="$(command cat -- "$tmp")" && [ -n "$cwd" ] && [ "$cwd" != "$PWD" ]; then
            builtin cd -- "$cwd"
        fi
        rm -f -- "$tmp"
    }
fi

if [[ -r /usr/share/zsh/plugins/zsh-autosuggestions/zsh-autosuggestions.zsh ]]; then
    ZSH_AUTOSUGGEST_STRATEGY=(history completion)
    ZSH_AUTOSUGGEST_HIGHLIGHT_STYLE='fg=8'
    source /usr/share/zsh/plugins/zsh-autosuggestions/zsh-autosuggestions.zsh
fi
