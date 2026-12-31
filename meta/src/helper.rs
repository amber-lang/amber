use crate::utils;
use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::visit::Visit;
use syn::{Data, DeriveInput, Error, Field, Ident, Type};

/// Generate the functions of `ContextHelper` for a struct
pub fn generate(input: &DeriveInput) -> TokenStream2 {
    if !matches!(&input.data, Data::Struct(_)) {
        return Error::new_spanned(
            &input.ident,
            "ContextHelper only supports structs, not enums or unions",
        )
        .into_compile_error();
    }

    let mut visitor = HelperVisitor::new(&input.ident);
    visitor.visit_data(&input.data);
    visitor.make_block()
}

struct HelperVisitor {
    name: Ident,
    functions: Vec<TokenStream2>,
}

impl HelperVisitor {
    fn new(name: &Ident) -> Self {
        Self {
            name: name.clone(),
            functions: Vec::new(),
        }
    }

    fn make_function(name: &Ident, ty: &Type) -> TokenStream2 {
        let concat = format!("set_{name}");
        let concat = Ident::new(&concat, name.span());
        quote! {
            /// Sets the field value and returns the previous value.
            pub fn #concat(&mut self, mut #name: #ty) -> #ty {
                use ::std::mem::swap;
                swap(&mut self.#name, &mut #name);
                #name
            }
        }
    }

    fn make_block(&self) -> TokenStream2 {
        utils::make_block(&self.name, &self.functions)
    }
}

impl<'a> Visit<'a> for HelperVisitor {
    fn visit_field(&mut self, field: &'a Field) {
        if field.attrs.iter().any(utils::is_context) {
            match (utils::get_type(field), &field.ident) {
                (Ok(ty), Some(name)) => self.functions.push(Self::make_function(name, ty)),
                (Ok(_), None) => {}
                (Err(error), _) => self.functions.push(error.into_compile_error()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::generate;
    use syn::parse_quote;

    #[test]
    fn functions_are_generated_for_context_fields() {
        let output = generate(&parse_quote! {
            struct Example {
                #[context]
                number: usize,
                #[context]
                borrowed: &'static str,
                #[other]
                #[context = "value"]
                plain: String,
            }
        })
        .to_string();
        assert!(output.contains("fn set_number "), "{output}");
        assert!(output.contains("swap (& mut self . number , & mut number) ; number"), "{output}");
        // Only the types with a path are supported
        assert!(output.contains("supports only named types"), "{output}");
        assert!(!output.contains("borrowed"));
        assert!(!output.contains("plain"));
    }

    #[test]
    fn fields_without_name_are_skipped() {
        let output = generate(&parse_quote! { struct Example(#[context] usize); });
        assert_eq!(output.to_string(), "impl Example { }");
    }

    #[test]
    fn enums_are_rejected() {
        let output = generate(&parse_quote! { enum Example { First } }).to_string();
        assert!(output.contains("ContextHelper only supports structs, not enums or unions"));
    }
}
