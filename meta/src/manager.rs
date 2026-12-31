use crate::utils;
use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::visit::Visit;
use syn::{Data, DeriveInput, Error, Field, Ident, PathSegment};

/// Generate the functions of `ContextManager` for a struct
pub fn generate(input: &DeriveInput) -> TokenStream2 {
    if !matches!(&input.data, Data::Struct(_)) {
        return Error::new_spanned(
            &input.ident,
            "ContextManager only supports structs, not enums or unions",
        )
        .into_compile_error();
    }

    let mut visitor = ManagerVisitor::new(&input.ident);
    visitor.visit_data(&input.data);
    visitor.make_block()
}

struct ManagerVisitor {
    name: Ident,
    functions: Vec<TokenStream2>,
}

impl ManagerVisitor {
    fn new(name: &Ident) -> Self {
        Self {
            name: name.clone(),
            functions: Vec::new(),
        }
    }

    fn make_with(name: &Ident, segment: &PathSegment) -> TokenStream2 {
        let concat = format!("with_{name}");
        let concat = Ident::new(&concat, name.span());
        quote! {
            /// Sets the field value (which must implement the `Copy` and
            /// `Clone` traits) and restores the previous value after the
            /// body function has returned.
            pub fn #concat<T, B>(&mut self, #name: #segment, mut body: B) -> T
            where
                B: FnMut(&mut Self) -> T,
            {
                // Native types are implicitly copied on clone.
                let prev = self.#name.clone();
                self.#name = #name;
                let result = body(self);
                self.#name = prev;
                result
            }
        }
    }

    fn make_with_ref(name: &Ident, segment: &PathSegment) -> TokenStream2 {
        let concat = format!("with_{name}_ref");
        let concat = Ident::new(&concat, name.span());
        quote! {
            /// Sets the field value by swapping the references, and
            /// restores the previous value after the body function has
            /// returned.
            pub fn #concat<T, B>(&mut self, #name: &mut #segment, mut body: B) -> T
            where
                B: FnMut(&mut Self) -> T,
            {
                use std::mem::swap;
                swap(&mut self.#name, #name);
                let result = body(self);
                swap(&mut self.#name, #name);
                result
            }
        }
    }

    fn make_with_fn(name: &Ident, segment: &PathSegment) -> TokenStream2 {
        let concat = format!("with_{name}_fn");
        let concat = Ident::new(&concat, name.span());
        quote! {
            /// Sets the field value on the encapsulated struct using
            /// its member function, and restores the previous value
            /// after the body function has returned.
            ///
            /// Additionally, to add setter functions designed to work
            /// with `with_foo_fn()`, annotate the encapsulated struct
            /// with `#[derive(ContextHelper)`, and required fields with
            /// `#[context]`.
            pub fn #concat<V, S, T, B>(&mut self, mut setter: S, value: V, mut body: B) -> T
            where
                S: FnMut(&mut #segment, V) -> V,
                B: FnMut(&mut Self) -> T,
            {
                let prev = setter(&mut self.#name, value);
                let result = body(self);
                setter(&mut self.#name, prev);
                result
            }
        }
    }

    fn make_block(&self) -> TokenStream2 {
        utils::make_block(&self.name, &self.functions)
    }
}

impl<'a> Visit<'a> for ManagerVisitor {
    fn visit_field(&mut self, field: &'a Field) {
        if field.attrs.iter().any(utils::is_context) {
            if let Some(name) = &field.ident {
                if let Some(segment) = utils::get_type(field) {
                    self.functions.push(Self::make_with(name, segment));
                    self.functions.push(Self::make_with_ref(name, segment));
                    self.functions.push(Self::make_with_fn(name, segment));
                }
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
        for name in ["with_number", "with_number_ref", "with_number_fn"] {
            assert!(output.contains(&format!("fn {name} ")), "{name} is missing in {output}");
        }
        // Only the types with a path are supported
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
        assert!(output.contains("ContextManager only supports structs, not enums or unions"));
    }
}
