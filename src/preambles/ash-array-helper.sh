# This helper function is responsible for:
# - building array to string
# - sorting the indexes
# - removing duplicate indexes
# - calculating array length

# __build_array_to_string <array name> <quotes?> <array(s) to copy from?>
__build_array_to_string() {
    __generated_array_string='';
    [ -z "$1" ] && return
    [ -n "$2" ] && __quotes="'"
    __arr="${3:-$1}"
    if [ -n "$3" ]; then
        eval "$1='' __array_length=0"
        __output_arr="$1"
        shift 2
        for __arr in $@; do
            eval "__array_elements=\"\${${__arr}}\"";
            __array_elements="$(printf '%s\n' $__array_elements | sort -nu)";
            for __arr_index in $__array_elements; do
               __array_length=$((__array_length+1))
                eval "
                __value=\"\$${__arr}_${__arr_index}\"
                ${__output_arr}=\"\${${__output_arr}} $__arr_index\"
                ${__output_arr}_${__arr_index}=\"\${__value}\"
                __generated_array_string=\"${__generated_array_string:-}${__quotes}\${__value}${__quotes} \"
                ";
            done
        done
        eval "${__output_arr}_length='${__array_length}'"
    else
        __arr="$1"
        eval "__array_elements=\"\${${__arr}}\" ${__arr}='' __array_length=0";
        __array_elements="$(printf '%s\n' $__array_elements | sort -nu)";
        for __arr_index in $__array_elements; do
            __array_length=$((__array_length+1))
            eval "
            __value=\"\$${__arr}_${__arr_index}\"
            ${__arr}=\"\${${__arr}} $__arr_index\"
            __generated_array_string=\"${__generated_array_string:-}${__quotes}\${__value}${__quotes} \"
            ";
        done
        eval "${1}_length='${__array_length}'"
    fi
    unset __value __arr __array_elements
    __generated_array_string="${__generated_array_string% }"
    
}