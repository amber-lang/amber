__sudo=
if [ "${EUID:-$(command -p id -u)}" -ne 0 ]; then
    __sudo=$(
        unset -f sudo doas 2>/dev/null || :
        command -v sudo || command -v doas || :
    )
fi
