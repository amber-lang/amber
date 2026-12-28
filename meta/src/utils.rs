use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::{Attribute, Error, Field, Ident, Meta, PathSegment, Type};

/// Implements multiple functions for a struct implementation block.
pub fn make_block(name: &Ident, functions: &Vec<TokenStream2>) -> TokenStream2 {
    // See [https://users.rust-lang.org/t/how-to-use-a-vector-of-tokenstreams-created-with-quote-within-quote/81092].
    quote! {
        impl #name {
            #(#functions)*
        }
    }
}

/// Tests whether a given field attribute is `#[context]`, for both
/// `#[derive(ContextManager)]` and `#[derive(ContextHelper)]` enhanced
/// structs.
pub fn is_context(attr: &Attribute) -> bool {
    if let Meta::Path(path) = &attr.meta {
        if let Some(segment) = path.segments.last() {
            if segment.ident == "context" {
                return true;
            }
        }
    }
    false
}

/// Gets the type of a given field.  Note, we use the `PathSegment` not
/// the contained `Ident`, because that supports generic field types
/// like `Option<String>`.
pub fn get_type(field: &Field) -> Result<&PathSegment, Error> {
    let segment = match &field.ty {
        Type::Path(path) => path.path.segments.last(),
        _ => None,
    };
    segment.ok_or_else(|| {
        Error::new_spanned(&field.ty, "`#[context]` supports only named types, such as `bool` or `Option<T>`")
    })
}

#[cfg(test)]
mod tests {
    use super::get_type;
    use syn::{parse_quote, ItemStruct};

    #[test]
    fn only_named_types_are_supported() {
        let input: ItemStruct = parse_quote! {
            struct Example {
                named: Option<bool>,
                tuple: (bool, bool),
            }
        };
        let types: Vec<_> = input.fields.iter().map(|field| get_type(field)).collect();
        assert_eq!(types[0].as_ref().unwrap().ident, "Option");
        let message = types[1].as_ref().unwrap_err().to_string();
        assert!(message.contains("supports only named types"), "{message}");
    }
}
