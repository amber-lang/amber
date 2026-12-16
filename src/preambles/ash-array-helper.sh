# This helper function is responsible for:
# - building array to string
# - sorting the indexes
# - removing duplicate indexes
# - calculating array length
__build_array_to_string() {
    [ -z "$1" ] && return
    [ -n "$2" ] && __quotes="'"
    __arr="${3:-$1}"
    __generated_array_string='';
    eval "__array_elements=\"\${${1}}\"";
    __array_elements="$(printf '%s\n' $__array_elements | sort -nu)";
    eval "
    ${__arr}=''
    __array_length=0
    "
    for __arr_index in $__array_elements; do
        __array_length=$((${__array_length}+1))
        eval "
            ${__arr}=\"\${${__arr}} $__arr_index\"
            __generated_array_string=\"${__generated_array_string:-}${__quotes}\$${__arr}_${__arr_index}${__quotes} \"
        ";
    done
    __generated_array_string="${__generated_array_string% }"
}