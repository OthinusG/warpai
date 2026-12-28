case "${SHELL##*/}" in
  bash|zsh)
    if [ -t 0 ] && [ -x "$HOME/.config/warpai/bin/warpai-companion" ] && [ "$(command -p uname -s)" = Linux ]; then
      __warpai_ctl_executable="$HOME/.config/warpai/bin/warpai-companion"
      @@VERIFIED@@
      case "${SHELL##*/}" in
        bash) __warpai_source=$BASH_EXECUTION_STRING ;;
        zsh) __warpai_source=$ZSH_EXECUTION_STRING ;;
      esac
      __warpai_body=${__warpai_source#*WARPAI_SSH_''BODY}
      if [ "$__warpai_body" != "$__warpai_source" ] && warpai __supports-ssh-shell >/dev/null 2>&1; then
        warpai __ssh-shell "${__warpai_body#?}"
        exit $?
      fi
    fi
    ;;
esac
: WARPAI_SSH_BODY
