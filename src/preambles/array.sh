typeset -a __AMBER_UNPACKED=()
__amber_array_pack() {
    __AMBER_PACKED=''
    for __AMBER_ITEM in "$@"; do
        __AMBER_PACKED+="${#__AMBER_ITEM}:$__AMBER_ITEM"
    done
}
__amber_array_unpack() {
    __AMBER_UNPACKED=()
    __AMBER_REST=$1
    while [ -n "$__AMBER_REST" ]; do
        __AMBER_LEN=${__AMBER_REST%%:*}
        # Casts can supply arbitrary text. Only use decimal lengths in arithmetic.
        case $__AMBER_LEN in
            ''|"$__AMBER_REST"|*[!0-9]*|0?*)
                echo 'Invalid nested array' >&2
                exit 1
                ;;
        esac
        __AMBER_REST=${__AMBER_REST#*:}
        __AMBER_ITEM=${__AMBER_REST:0:__AMBER_LEN}
        if [ "${#__AMBER_ITEM}" != "$__AMBER_LEN" ]; then
            echo 'Invalid nested array' >&2
            exit 1
        fi
        __AMBER_UNPACKED+=("$__AMBER_ITEM")
        __AMBER_REST=${__AMBER_REST:__AMBER_LEN}
    done
}
__amber_array_join() {
    if (( $1 == 1 )); then
        shift
        __AMBER_DISPLAY+="$*"
        return
    fi
    __AMBER_SEP=''
    for __AMBER_ROW in "${@:2}"; do
        __AMBER_DISPLAY+="${__AMBER_SEP}["
        __amber_array_unpack "$__AMBER_ROW"
        __amber_array_join "$(($1 - 1))" "${__AMBER_UNPACKED[@]}"
        __AMBER_DISPLAY+=']'
        __AMBER_SEP=' '
    done
}
__amber_array_display() {
    __AMBER_DISPLAY=''
    __amber_array_join "$@"
}
