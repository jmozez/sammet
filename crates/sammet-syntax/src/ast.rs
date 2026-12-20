//! The syntax tree (section 4).

use std::rc::Rc;

use crate::source::Span;

/// A name with its location.
#[derive(Clone, Debug, PartialEq)]
pub struct Ident {
    pub name: String,
    pub span: Span,
}

/// A whole file or REPL input: statements run from top to bottom.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub stmts: Vec<Stmt>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StmtKind {
    Let(LetStmt),
    Fn(Rc<FnDecl>),
    While {
        cond: Expr,
        body: Block,
    },
    For {
        var: Ident,
        iter: Expr,
        body: Block,
    },
    Return(Option<Expr>),
    Break,
    Continue,
    /// `place = value`; the parser guarantees `target` is a place (section 4.3).
    Assign {
        target: Expr,
        value: Expr,
    },
    Expr(Expr),
}

#[derive(Clone, Debug, PartialEq)]
pub struct LetStmt {
    pub mutable: bool,
    pub name: Ident,
    pub ty: Option<TypeExpr>,
    pub value: Expr,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FnDecl {
    pub name: Ident,
    pub params: Vec<Param>,
    pub ret: Option<TypeExpr>,
    pub body: Block,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub name: Ident,
    pub ty: Option<TypeExpr>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExprKind {
    Int(i64),
    Float(f64),
    Str(String),
    Bool(bool),
    Na,
    /// The unit value `()`.
    Unit,
    Ident(String),
    Vector(Vec<Expr>),
    Unary {
        op: UnaryOp,
        operand: Box<Expr>,
    },
    /// Binary operators, including the short-circuit `&&` and `||`.
    Binary {
        op: BinaryOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    /// Half-open range `start..end`.
    Range {
        start: Box<Expr>,
        end: Box<Expr>,
    },
    /// A call. Pipes are rewritten into calls by the parser (section 4.7).
    Call {
        callee: Box<Expr>,
        args: Vec<Arg>,
    },
    Index {
        target: Box<Expr>,
        index: Box<Expr>,
    },
    /// `x.name` (parsed, later stage).
    Member {
        target: Box<Expr>,
        name: Ident,
    },
    /// `x.name(args)`; only `v.push(x)` is Stage 1 core.
    MethodCall {
        target: Box<Expr>,
        method: Ident,
        args: Vec<Arg>,
    },
    If {
        cond: Box<Expr>,
        then_block: Block,
        /// Either another `If` or a `Block` expression.
        else_branch: Option<Box<Expr>>,
    },
    Block(Block),
    /// `lhs ~ rhs` or `~ rhs` (parsed, later stage).
    Formula {
        lhs: Option<Box<Expr>>,
        rhs: Box<Expr>,
    },
    /// `9.81 [m/s^2]` (parsed, later stage).
    UnitLiteral {
        value: Box<Expr>,
        unit: UnitExpr,
    },
}

/// A call argument, positional or named (`name = value`).
#[derive(Clone, Debug, PartialEq)]
pub struct Arg {
    pub name: Option<Ident>,
    pub value: Expr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Not,
}

impl UnaryOp {
    pub fn symbol(self) -> &'static str {
        match self {
            UnaryOp::Neg => "-",
            UnaryOp::Not => "!",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

impl BinaryOp {
    pub fn symbol(self) -> &'static str {
        match self {
            BinaryOp::Add => "+",
            BinaryOp::Sub => "-",
            BinaryOp::Mul => "*",
            BinaryOp::Div => "/",
            BinaryOp::Rem => "%",
            BinaryOp::Pow => "^",
            BinaryOp::Eq => "==",
            BinaryOp::Ne => "!=",
            BinaryOp::Lt => "<",
            BinaryOp::Le => "<=",
            BinaryOp::Gt => ">",
            BinaryOp::Ge => ">=",
            BinaryOp::And => "&&",
            BinaryOp::Or => "||",
        }
    }

    /// True for `==`, `!=`, `<`, `<=`, `>` and `>=`.
    pub fn is_comparison(self) -> bool {
        matches!(
            self,
            BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge
        )
    }
}

/// A type annotation such as `Int`, `Vec<Float>`, `Fn(Int) -> Int` or
/// `Float[m/s]`.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeExpr {
    pub kind: TypeKind,
    /// Unit suffix (parsed, later stage).
    pub unit: Option<UnitExpr>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TypeKind {
    Named(Ident),
    Generic {
        name: Ident,
        arg: Box<TypeExpr>,
    },
    Fn {
        params: Vec<TypeExpr>,
        ret: Box<TypeExpr>,
    },
}

/// A unit expression such as `m/s^2` (parsed, later stage).
#[derive(Clone, Debug, PartialEq)]
pub struct UnitExpr {
    pub kind: UnitKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UnitKind {
    Name(String),
    /// The dimensionless `1`, as in `1/m`.
    One,
    Mul(Box<UnitExpr>, Box<UnitExpr>),
    Div(Box<UnitExpr>, Box<UnitExpr>),
    Pow(Box<UnitExpr>, i64),
}

impl UnitExpr {
    /// Renders the unit back to source form, fully parenthesised.
    pub fn to_source(&self) -> String {
        match &self.kind {
            UnitKind::Name(n) => n.clone(),
            UnitKind::One => "1".to_string(),
            UnitKind::Mul(a, b) => format!("({}*{})", a.to_source(), b.to_source()),
            UnitKind::Div(a, b) => format!("({}/{})", a.to_source(), b.to_source()),
            UnitKind::Pow(a, n) => format!("{}^{}", a.to_source(), n),
        }
    }
}

impl Expr {
    /// A compact, fully parenthesised rendering of the expression, used by
    /// tests and debugging tools to show how the parser grouped it.
    pub fn to_sexpr(&self) -> String {
        fn args_s(args: &[Arg]) -> String {
            args.iter()
                .map(|a| match &a.name {
                    Some(n) => format!(" {}={}", n.name, a.value.to_sexpr()),
                    None => format!(" {}", a.value.to_sexpr()),
                })
                .collect()
        }
        fn block_s(b: &Block) -> String {
            let mut s = String::from("{");
            for (i, st) in b.stmts.iter().enumerate() {
                if i > 0 {
                    s.push(';');
                }
                s.push(' ');
                s.push_str(&st.to_sexpr());
            }
            s.push_str(" }");
            s
        }
        match &self.kind {
            ExprKind::Int(n) => n.to_string(),
            ExprKind::Float(f) => format!("{f:?}"),
            ExprKind::Str(s) => format!("{s:?}"),
            ExprKind::Bool(b) => b.to_string(),
            ExprKind::Na => "na".to_string(),
            ExprKind::Unit => "()".to_string(),
            ExprKind::Ident(n) => n.clone(),
            ExprKind::Vector(items) => {
                let inner: Vec<String> = items.iter().map(|e| e.to_sexpr()).collect();
                format!("[{}]", inner.join(" "))
            }
            ExprKind::Unary { op, operand } => format!("({} {})", op.symbol(), operand.to_sexpr()),
            ExprKind::Binary { op, lhs, rhs } => {
                format!("({} {} {})", op.symbol(), lhs.to_sexpr(), rhs.to_sexpr())
            }
            ExprKind::Range { start, end } => {
                format!("(.. {} {})", start.to_sexpr(), end.to_sexpr())
            }
            ExprKind::Call { callee, args } => {
                format!("(call {}{})", callee.to_sexpr(), args_s(args))
            }
            ExprKind::Index { target, index } => {
                format!("(index {} {})", target.to_sexpr(), index.to_sexpr())
            }
            ExprKind::Member { target, name } => format!("(. {} {})", target.to_sexpr(), name.name),
            ExprKind::MethodCall {
                target,
                method,
                args,
            } => format!(
                "(method {} {}{})",
                target.to_sexpr(),
                method.name,
                args_s(args)
            ),
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => match else_branch {
                Some(e) => format!(
                    "(if {} {} {})",
                    cond.to_sexpr(),
                    block_s(then_block),
                    e.to_sexpr()
                ),
                None => format!("(if {} {})", cond.to_sexpr(), block_s(then_block)),
            },
            ExprKind::Block(b) => block_s(b),
            ExprKind::Formula { lhs, rhs } => match lhs {
                Some(l) => format!("(~ {} {})", l.to_sexpr(), rhs.to_sexpr()),
                None => format!("(~ {})", rhs.to_sexpr()),
            },
            ExprKind::UnitLiteral { value, unit } => {
                format!("(unit {} {})", value.to_sexpr(), unit.to_source())
            }
        }
    }
}

impl Stmt {
    /// A compact rendering of the statement, in the style of [`Expr::to_sexpr`].
    pub fn to_sexpr(&self) -> String {
        match &self.kind {
            StmtKind::Let(l) => format!(
                "(let{} {}{} {})",
                if l.mutable { " mut" } else { "" },
                l.name.name,
                if l.ty.is_some() { ":T" } else { "" },
                l.value.to_sexpr()
            ),
            StmtKind::Fn(f) => {
                let params: Vec<&str> = f.params.iter().map(|p| p.name.name.as_str()).collect();
                format!("(fn {} ({}))", f.name.name, params.join(" "))
            }
            StmtKind::While { cond, .. } => format!("(while {})", cond.to_sexpr()),
            StmtKind::For { var, iter, .. } => format!("(for {} {})", var.name, iter.to_sexpr()),
            StmtKind::Return(Some(e)) => format!("(return {})", e.to_sexpr()),
            StmtKind::Return(None) => "(return)".to_string(),
            StmtKind::Break => "break".to_string(),
            StmtKind::Continue => "continue".to_string(),
            StmtKind::Assign { target, value } => {
                format!("(= {} {})", target.to_sexpr(), value.to_sexpr())
            }
            StmtKind::Expr(e) => e.to_sexpr(),
        }
    }
}
