# Bash 3.2 has no associative arrays. Only compiler fields and validated
# decimal indices enter variable names. Data is always passed as a value.
__amber_load() {
    __AMBER_FIELD=__AMBER_HEAP_$1_$2
    __AMBER_VALUE=${!__AMBER_FIELD-}
    __AMBER_FOUND=${!__AMBER_FIELD+1}
}
__amber_save() {
    printf -v "__AMBER_HEAP_$1_$2" '%s' "$3"
}
