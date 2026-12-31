use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::{Attribute, Error, Field, Ident, Meta, Type};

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

/// Gets the type of a given field with its whole path, such as
/// `Option<String>` or `crate::utils::Scope`.
pub fn get_type(field: &Field) -> Result<&Type, Error> {
    match &field.ty {
        Type::Path(_) => Ok(&field.ty),
        _ => Err(Error::new_spanned(&field.ty, "`#[context]` supports only named types, such as `bool` or `Option<T>`")),
    }
}

#[cfg(test)]
mod tests {
    use super::get_type;
    use crate::{helper::HelperVisitor, manager::ManagerVisitor};
    use quote::ToTokens;
    use syn::{parse_quote, visit::Visit, Data, DeriveInput};

    #[test]
    fn only_named_types_are_supported() {
        let input: DeriveInput = parse_quote! {
            struct Example {
                named: std::option::Option<bool>,
                tuple: (bool, bool),
            }
        };
        let Data::Struct(data) = &input.data else { unreachable!() };
        let types: Vec<_> = data.fields.iter().map(get_type).collect();
        assert_eq!(types[0].as_ref().unwrap().to_token_stream().to_string(), "std :: option :: Option < bool >");
        let message = types[1].as_ref().err().unwrap().to_string();
        assert!(message.contains("supports only named types"), "{message}");
    }

    #[test]
    fn unnamed_fields_need_a_named_type_too() {
        let input: DeriveInput = parse_quote! { struct Example(#[context] (bool, bool)); };
        let mut helper = HelperVisitor::new(&input.ident);
        helper.visit_derive_input(&input);
        let mut manager = ManagerVisitor::new(&input.ident);
        manager.visit_derive_input(&input);
        for output in [helper.make_block(), manager.make_block()] {
            assert!(output.to_string().contains("supports only named types"), "{output}");
        }
    }
}
