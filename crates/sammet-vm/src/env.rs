//! Lexical environments: chains of scopes holding bindings.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use sammet_check::Ty;

use crate::value::Value;

/// A shared, mutable scope.
pub type Env = Rc<RefCell<Scope>>;

/// One binding: its current value, whether it may be reassigned, and the
/// type it keeps (section 5.2).
#[derive(Clone, Debug)]
pub struct Binding {
    pub value: Value,
    pub mutable: bool,
    pub ty: Ty,
}

/// The bindings of one block, with a link to the enclosing scope.
#[derive(Debug, Default)]
pub struct Scope {
    vars: HashMap<String, Binding>,
    parent: Option<Env>,
}

/// Creates a new scope inside `parent`.
pub fn new_env(parent: Option<Env>) -> Env {
    Rc::new(RefCell::new(Scope {
        vars: HashMap::new(),
        parent,
    }))
}

/// Looks a name up through the chain of scopes.
pub fn lookup(env: &Env, name: &str) -> Option<Value> {
    let mut cur = env.clone();
    loop {
        let parent = {
            let scope = cur.borrow();
            if let Some(b) = scope.vars.get(name) {
                return Some(b.value.clone());
            }
            scope.parent.clone()
        };
        cur = parent?;
    }
}

/// Adds or replaces (shadows) a binding in this scope.
pub fn define(env: &Env, name: &str, binding: Binding) {
    env.borrow_mut().vars.insert(name.to_string(), binding);
}

/// Runs `f` on the nearest binding called `name`, if there is one.
pub fn with_binding_mut<R>(env: &Env, name: &str, f: impl FnOnce(&mut Binding) -> R) -> Option<R> {
    let mut cur = env.clone();
    loop {
        let parent = {
            let mut scope = cur.borrow_mut();
            if let Some(b) = scope.vars.get_mut(name) {
                return Some(f(b));
            }
            scope.parent.clone()
        };
        cur = parent?;
    }
}
