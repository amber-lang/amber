pub mod arithmetic;
pub mod block;
pub mod comment;
pub mod condition;
pub mod fragment;
pub mod function_call;
pub mod function_decl;
pub mod interpolable;
pub mod list;
pub mod log;
pub mod raw;
pub mod subprocess;
pub mod var_expr;
pub mod var_stmt;

#[macro_export]
macro_rules! fragments {
    ($($token:expr),+) => {
        ListFragment::new(vec![
            $(fragments!(@internal $token)),*
        ]).to_frag()
    };
    ($token:expr) => {
        fragments!(@internal $token)
    };
    (@internal $val:literal) => {
        RawFragment::new($val).to_frag()
    };
    (@internal $val:expr) => {
        $val
    };
}

#[macro_export]
macro_rules! raw_fragment {
    ($($args:expr),+) => {
        RawFragment::from(format!($($args),+)).to_frag()
    };
}

#[macro_export]
macro_rules! eval_context {
    ($meta:expr, $value:expr, $body:block) => {{
        let temp = $meta.eval_ctx;
        $meta.eval_ctx = $value;
        let result = $body;
        $meta.eval_ctx = temp;
        result
    }};
}
