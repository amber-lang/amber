# Zero is the immutable empty array. A shared node is detached on its
# next write. Children only become shared when their parent is copied.
__AMBER_NEXT_ID=0
__amber_new() {
    __AMBER_NEXT_ID=$((__AMBER_NEXT_ID + 1))
    __AMBER_ID=$__AMBER_NEXT_ID
}
__amber_share() {
    __amber_save "$1" shared 1
}
__amber_array_length() {
    __amber_load "$1" size
    __AMBER_VALUE=${__AMBER_VALUE:-0}
}
__amber_bounds() {
    printf 'Index out of bounds (at %s)\n' "$1" >&2
    exit 1
}
__amber_index() {
    case ${2#-} in ''|*[!0-9]*) __amber_bounds "$3" ;; esac
    __AMBER_INDEX=$2
    if [ "$2" -lt 0 ]; then
        __amber_load "$1" end
        __AMBER_INDEX=$((__AMBER_VALUE + $2))
        (( __AMBER_INDEX >= 0 )) || __amber_bounds "$3"
    fi
}
__amber_array_get() {
    __amber_index "$@"
    __amber_load "$1" "$__AMBER_INDEX"
    [ -n "$__AMBER_FOUND" ] || __amber_bounds "$3"
}
# Keep an enumeration of occupied indices so sparse writes do not
# require allocating or walking every index up to the largest one.
__amber_array_set() {
    __amber_load "$1" "$2"
    if [ -z "$__AMBER_FOUND" ]; then
        __amber_array_length "$1"
        __amber_save "$1" "k$__AMBER_VALUE" "$2"
        __amber_save "$1" size "$((__AMBER_VALUE + 1))"
        __amber_load "$1" end
        if (( $2 >= __AMBER_VALUE )); then
            __amber_save "$1" end "$(($2 + 1))"
        fi
    fi
    __amber_save "$1" "$2" "$3"
}
__amber_array_new() {
    __AMBER_ID=0
    if (( $# )); then
        __amber_new
        __AMBER_N=0
        for __AMBER_ITEM in "$@"; do
            __amber_save "$__AMBER_ID" "k$__AMBER_N" "$__AMBER_N"
            __amber_save "$__AMBER_ID" "$__AMBER_N" "$__AMBER_ITEM"
            __AMBER_N=$((__AMBER_N + 1))
        done
        __amber_save "$__AMBER_ID" size "$#"
        __amber_save "$__AMBER_ID" end "$#"
    fi
}
# The first half of the arguments are native keys, the second their values.
function __amber_array_import {
    typeset n=$(($# / 2)) i
    typeset -a keys=("${@:1:n}")
    shift "$n"
    __AMBER_ID=0
    if (( n )); then __amber_new; fi
    i=0
    for __AMBER_ITEM in "$@"; do
        __amber_array_set "$__AMBER_ID" "${keys[i]}" "$__AMBER_ITEM"
        i=$((i + 1))
    done
}
typeset -a __AMBER_ITEMS=()
# Reconstruct a native array only for operations consuming a whole row.
# Snapshotting a list of object references makes those children shared.
__amber_array_export() {
    __AMBER_ITEMS=()
    __amber_array_length "$1"
    __AMBER_COUNT=$__AMBER_VALUE
    for ((__AMBER_I=0; __AMBER_I<__AMBER_COUNT; __AMBER_I++)); do
        __amber_load "$1" "k$__AMBER_I"
        __AMBER_KEY=$__AMBER_VALUE
        __amber_load "$1" "$__AMBER_KEY"
        __AMBER_ITEMS[__AMBER_KEY]=$__AMBER_VALUE
        if [ "$2" = share ]; then __amber_share "$__AMBER_VALUE"; fi
    done
}
__amber_array_detach() {
    __AMBER_ID=$1
    if [ "${1:-0}" = 0 ]; then
        __amber_new
        return
    fi
    __amber_load "$1" shared
    if [ -n "$__AMBER_VALUE" ]; then
        __amber_new
        __amber_array_length "$1"
        __AMBER_COUNT=$__AMBER_VALUE
        for ((__AMBER_I=0; __AMBER_I<__AMBER_COUNT; __AMBER_I++)); do
            __amber_load "$1" "k$__AMBER_I"
            __AMBER_KEY=$__AMBER_VALUE
            __amber_load "$1" "$__AMBER_KEY"
            if [ -n "$2" ]; then __amber_share "$__AMBER_VALUE"; fi
            __amber_array_set "$__AMBER_ID" "$__AMBER_KEY" "$__AMBER_VALUE"
        done
    fi
}
# Arguments are the collection shape, root ID, new value, then pairs of
# indices and source locations. Detach parents before mutating children.
function __amber_write {
    typeset child=${1#?} parent key
    __amber_array_detach "$2" "$child"
    parent=$__AMBER_ID
    __amber_index "$parent" "$4" "$5"
    key=$__AMBER_INDEX
    if (( $# > 5 )); then
        __amber_load "$parent" "$key"
        [ -n "$__AMBER_FOUND" ] || __amber_bounds "$5"
        __amber_write "$child" "$__AMBER_VALUE" "$3" "${@:6}"
        __amber_array_set "$parent" "$key" "$__AMBER_ID"
    else
        __amber_array_set "$parent" "$key" "$3"
    fi
    __AMBER_ID=$parent
}
__amber_array_concat() {
    __amber_array_export "$2" share
    set -- "$1" "$3" "${__AMBER_ITEMS[@]}"
    if [ "$2" = append ]; then
        if (( $# == 2 )); then __AMBER_ID=$1; return; fi
        __amber_array_detach "$1" a
        __amber_load "$__AMBER_ID" end
        __AMBER_N=${__AMBER_VALUE:-0}
        for __AMBER_ITEM in "${@:3}"; do
            __amber_array_set "$__AMBER_ID" "$__AMBER_N" "$__AMBER_ITEM"
            __AMBER_N=$((__AMBER_N + 1))
        done
    else
        __amber_array_export "$1" share
        __amber_array_new "${__AMBER_ITEMS[@]}" "${@:3}"
    fi
}
__amber_array_slice() {
    __amber_array_export "$1" "$4"
    __amber_array_new "${__AMBER_ITEMS[@]:$2:$3}"
}
function __amber_render {
    if [ -z "$1" ]; then
        __AMBER_DISPLAY+="$2"
        return
    fi
    typeset item sep=''
    __amber_array_export "$2" read
    if [ "$3" = inner ]; then __AMBER_DISPLAY+='['; fi
    for item in "${__AMBER_ITEMS[@]}"; do
        __AMBER_DISPLAY+="$sep"
        __amber_render "${1#?}" "$item" inner
        sep=' '
    done
    if [ "$3" = inner ]; then __AMBER_DISPLAY+=']'; fi
}
__amber_display() {
    __AMBER_DISPLAY=''
    __amber_render "$1" "$2" outer
}
function __amber_equal {
    if [ "$2" = "$3" ]; then return 0; fi
    [ -n "$1" ] || return 1
    typeset size i key left
    __amber_array_length "$2"
    size=$__AMBER_VALUE
    __amber_array_length "$3"
    [ "$size" = "$__AMBER_VALUE" ] || return 1
    for ((i=0; i<size; i++)); do
        __amber_load "$2" "k$i"
        key=$__AMBER_VALUE
        __amber_load "$2" "$key"
        left=$__AMBER_VALUE
        __amber_load "$3" "$key"
        [ -n "$__AMBER_FOUND" ] || return 1
        __amber_equal "${1#?}" "$left" "$__AMBER_VALUE" || return 1
    done
    return 0
}
__amber_compare() {
    if __amber_equal "$@"; then __AMBER_EQUAL=1; else __AMBER_EQUAL=0; fi
}
