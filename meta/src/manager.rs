use crate::utils;
use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::visit::Visit;
use syn::{Field, Ident, PathSegment};

pub struct ManagerVisitor {
    name: Ident,
    functions: Vec<TokenStream2>,
}

impl ManagerVisitor {
    pub fn new(name: &Ident) -> Self {
        Self {
            name: name.clone(),
            functions: Vec::new(),
        }
    }

    /// Declares a guard that puts the previous value back when it goes out of
    /// scope, also when the body function panics.
    fn make_restore() -> TokenStream2 {
        quote! {
            struct Restore<'a, C, V, F: FnMut(&mut C, &mut V)> {
                context: &'a mut C,
                value: V,
                swap: F,
            }

            impl<C, V, F: FnMut(&mut C, &mut V)> Drop for Restore<'_, C, V, F> {
                fn drop(&mut self) {
                    (self.swap)(self.context, &mut self.value);
                }
            }
        }
    }

    fn make_with(name: &Ident, segment: &PathSegment) -> TokenStream2 {
        let concat = format!("with_{name}");
        let concat = Ident::new(&concat, name.span());
        let restore = Self::make_restore();
        quote! {
            /// Sets the field value (which must implement the `Copy` and
            /// `Clone` traits) and restores the previous value after the
            /// body function has returned.
            pub fn #concat<T, B>(&mut self, #name: #segment, mut body: B) -> T
            where
                B: FnMut(&mut Self) -> T,
            {
                #restore
                let mut restore = Restore {
                    context: self,
                    value: #name,
                    swap: |context: &mut Self, value: &mut #segment| std::mem::swap(&mut context.#name, value),
                };
                (restore.swap)(restore.context, &mut restore.value);
                body(restore.context)
            }
        }
    }

    fn make_with_ref(name: &Ident, segment: &PathSegment) -> TokenStream2 {
        let concat = format!("with_{name}_ref");
        let concat = Ident::new(&concat, name.span());
        let restore = Self::make_restore();
        quote! {
            /// Sets the field value by swapping the references, and
            /// restores the previous value after the body function has
            /// returned.
            pub fn #concat<T, B>(&mut self, #name: &mut #segment, mut body: B) -> T
            where
                B: FnMut(&mut Self) -> T,
            {
                #restore
                let mut restore = Restore {
                    context: self,
                    value: #name,
                    swap: |context: &mut Self, value: &mut &mut #segment| std::mem::swap(&mut context.#name, *value),
                };
                (restore.swap)(restore.context, &mut restore.value);
                body(restore.context)
            }
        }
    }

    fn make_with_fn(name: &Ident, segment: &PathSegment) -> TokenStream2 {
        let concat = format!("with_{name}_fn");
        let concat = Ident::new(&concat, name.span());
        let restore = Self::make_restore();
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
                #restore
                let previous = setter(&mut self.#name, value);
                let mut restore = Restore {
                    context: self,
                    value: Some(previous),
                    swap: |context: &mut Self, value: &mut Option<V>| {
                        if let Some(previous) = value.take() {
                            setter(&mut context.#name, previous);
                        }
                    },
                };
                body(restore.context)
            }
        }
    }

    pub fn make_block(&self) -> TokenStream2 {
        utils::make_block(&self.name, &self.functions)
    }
}

impl<'a> Visit<'a> for ManagerVisitor {
    fn visit_field(&mut self, field: &'a Field) {
        if field.attrs.iter().any(utils::is_context) {
            if let Some(name) = &field.ident {
                match utils::get_type(field) {
                    Ok(segment) => {
                        self.functions.push(Self::make_with(name, segment));
                        self.functions.push(Self::make_with_ref(name, segment));
                        self.functions.push(Self::make_with_fn(name, segment));
                    }
                    Err(error) => self.functions.push(error.into_compile_error()),
                }
            }
        }
    }
}
