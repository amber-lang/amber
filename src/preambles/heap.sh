# Internal keys are object IDs paired with indices or runtime field names.
typeset -A __AMBER_HEAP
__amber_load() {
    __AMBER_VALUE=${__AMBER_HEAP[$1_$2]-}
    __AMBER_FOUND=${__AMBER_HEAP[$1_$2]+1}
}
__amber_save() {
    __AMBER_HEAP[$1_$2]=$3
}
