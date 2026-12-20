pub mod comment;
pub mod comment_doc;
pub mod stmt;

bitflags::bitflags! {
    /// Represents all possible control flow outcomes of a statement or block.
    /// An empty set means execution never leaves the statement or block.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Flow: u8 {
        /// Move to the next instruction
        const NEXT     = 0b0001;
        /// Return also represents `fail` and `exit`
        const RETURN   = 0b0010;
        const BREAK    = 0b0100;
        const CONTINUE = 0b1000;
    }
}

impl Flow {
    /// Take the next outcome only if this one is NEXT
    pub fn then(mut self, next: Self) -> Self {
        if self.contains(Self::NEXT) {
            self.remove(Self::NEXT);
            self.insert(next);
        }
        self
    }

    /// The loop consumes its own breaks and continues.
    pub fn loop_outcomes(self, may_skip: bool) -> Self {
        let mut outcomes = self & Self::RETURN;
        if may_skip || self.contains(Self::BREAK) {
            outcomes |= Self::NEXT;
        }
        outcomes
    }
}

#[macro_export]
macro_rules! parse_statement {
    ([$($stmt:ident),*], |$module:ident, $cons:ident| $body:expr) => {{
        let mut error = None;
        $(
            let mut $module = $stmt::new();
            let $cons = |module: $stmt| StmtType::$stmt(module.into());
            match $body {
                Ok(()) => return Ok(()),
                Err(failure) => {
                    match failure {
                        Failure::Loud(err) => return Err(Failure::Loud(err)),
                        Failure::Quiet(err) => error = Some(err)
                    }
                }
            }
        )*
        Err(Failure::Quiet(error.unwrap()))
    }};
}
