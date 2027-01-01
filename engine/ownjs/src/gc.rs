//! The heap and its precise stop-the-world mark-sweep collector. Handles are indices into `cells`,
//! so there is no raw pointer and no `unsafe`. Roots are supplied by the VM (registers, globals,
//! function constants); the VM only collects at instruction boundaries where every live value is in a
//! register, so natives never need to protect temporaries.
use crate::jsstr::JsString;
use crate::value::Value;
use std::collections::HashMap;

pub enum JsStr {
    Flat(JsString),
    Rope(u32, u32, u32),
} // Rope(left, right, length in code units)
pub enum Kind {
    Plain,
    Array(Vec<Value>),
    Func(u32),
    /// function id + environment value (an Array-kind cell, slot 0 = parent env)
    Closure(u32, Value),
    Native(u32),
    /// ArrayBuffer storage
    Buffer(Vec<u8>),
    /// a typed-array view of a `Buffer` cell
    Typed {
        buf: Value,
        off: u32,
        len: u32,
        kind: u8,
    },
    /// (target, handler)
    Proxy(Value, Value),
    /// a generator or async function activation
    Generator(Box<GenState>),
    /// built-in array / string iterator (symbol.rs); `target` is undefined once exhausted
    Iter {
        target: Value,
        index: usize,
        kind: u8,
    },
}
/// A suspended activation: its register frame and handlers, moved out of the register file.
pub struct GenState {
    /// 0 not started, 1 suspended at a `yield` / `await`, 2 running, 3 finished
    pub status: u8,
    pub fid: u32,
    /// relative to the function's start
    pub pc: u32,
    /// the register that receives the sent value; the next one receives the completion
    pub resume: u16,
    /// the callee, then the frame (`this`, parameters, locals, temporaries)
    pub regs: Vec<Value>,
    pub argc: usize,
    /// (exception register, pc) of the `try` blocks the suspension is inside
    pub handlers: Vec<(u32, u32)>,
}
pub struct Obj {
    pub shape: u32,
    pub slots: Vec<Value>,
    pub kind: Kind,
    pub dict: Option<Box<Dict>>, // used only when shape == DICT_SHAPE
    /// prototype object handle, NIL = none
    pub proto: u32,
    /// function objects: `length`/`name`/`prototype` have been materialised (lazy, on first observation)
    pub meta: bool,
    /// preventExtensions/seal/freeze: no new properties
    pub non_ext: bool,
    /// private fields, methods and accessors: invisible to every reflective operation
    pub privates: Option<Box<Vec<Private>>>,
}
#[derive(Clone, Copy)]
pub struct Private {
    /// the private name, one per class evaluation
    pub name: u32,
    /// 0 field, 1 method, 2 getter, 3 setter, 4 getter and setter
    pub kind: u8,
    /// the value, the method or the getter
    pub value: Value,
    pub set: Value,
}
#[derive(Default)]
pub struct Dict {
    pub keys: Vec<u32>,
    pub vals: Vec<Value>,
    pub idx: HashMap<u32, usize>,
    /// property attribute bits (F_* in vm.rs) for the keys that differ from the default
    pub flags: HashMap<u32, u8>,
}
pub enum Cell {
    Free(u32),
    Str(JsStr),
    Obj(Box<Obj>),
}
pub const NIL: u32 = u32::MAX;
static EMPTY: JsString = JsString::Latin1(Vec::new());

pub struct Heap {
    pub cells: Vec<Cell>,
    marks: Vec<bool>,
    free: u32,
    pub allocs_since_gc: usize,
    pub threshold: usize,
    pub collections: usize,
}
impl Heap {
    pub fn new() -> Heap {
        Heap {
            cells: Vec::new(),
            marks: Vec::new(),
            free: NIL,
            allocs_since_gc: 0,
            threshold: 200_000,
            collections: 0,
        }
    }
    fn alloc(&mut self, c: Cell) -> u32 {
        self.allocs_since_gc += 1;
        if self.free != NIL {
            let h = self.free;
            if let Cell::Free(n) = self.cells[h as usize] {
                self.free = n;
            }
            self.cells[h as usize] = c;
            h
        } else {
            self.cells.push(c);
            self.marks.push(false);
            (self.cells.len() - 1) as u32
        }
    }
    pub fn alloc_str(&mut self, s: impl Into<JsString>) -> u32 {
        self.alloc(Cell::Str(JsStr::Flat(s.into())))
    }
    pub fn alloc_rope(&mut self, l: u32, r: u32, len: u32) -> u32 {
        self.alloc(Cell::Str(JsStr::Rope(l, r, len)))
    }
    pub fn alloc_obj(&mut self, shape: u32, kind: Kind) -> u32 {
        self.alloc(Cell::Obj(Box::new(Obj {
            shape,
            slots: Vec::new(),
            kind,
            dict: None,
            proto: NIL,
            meta: false,
            non_ext: false,
            privates: None,
        })))
    }
    pub fn should_collect(&self) -> bool {
        self.allocs_since_gc >= self.threshold
    }
    pub fn str_len(&self, h: u32) -> usize {
        match &self.cells[h as usize] {
            Cell::Str(JsStr::Flat(s)) => s.len(),
            Cell::Str(JsStr::Rope(_, _, n)) => *n as usize,
            _ => 0,
        }
    }
    /// Flatten a rope in place (iterative: ropes from `s += x` loops are left-deep and very tall).
    pub fn flatten(&mut self, h: u32) -> &JsString {
        if let Cell::Str(JsStr::Rope(_, _, n)) = &self.cells[h as usize] {
            let mut out = JsString::with_capacity(*n as usize);
            let mut stack = vec![h];
            while let Some(c) = stack.pop() {
                match &self.cells[c as usize] {
                    Cell::Str(JsStr::Flat(s)) => out.push_str(s),
                    Cell::Str(JsStr::Rope(l, r, _)) => {
                        stack.push(*r);
                        stack.push(*l);
                    }
                    _ => {}
                }
            }
            self.cells[h as usize] = Cell::Str(JsStr::Flat(out));
        }
        match &self.cells[h as usize] {
            Cell::Str(JsStr::Flat(s)) => s,
            _ => &EMPTY,
        }
    }
    /// an already flattened string (see `flatten`)
    pub fn flat(&self, h: u32) -> &JsString {
        match &self.cells[h as usize] {
            Cell::Str(JsStr::Flat(s)) => s,
            _ => &EMPTY,
        }
    }
    pub fn obj(&self, h: u32) -> &Obj {
        match &self.cells[h as usize] {
            Cell::Obj(o) => o,
            _ => panic!("not an object"),
        }
    }
    pub fn obj_mut(&mut self, h: u32) -> &mut Obj {
        match &mut self.cells[h as usize] {
            Cell::Obj(o) => o,
            _ => panic!("not an object"),
        }
    }

    /// Mark from `roots`, sweep everything else. Returns live cell count.
    pub fn collect(&mut self, roots: &[Value]) -> usize {
        for m in self.marks.iter_mut() {
            *m = false;
        }
        let mut work: Vec<u32> = roots
            .iter()
            .filter(|v| v.is_heap())
            .map(|v| v.handle())
            .collect();
        while let Some(h) = work.pop() {
            let hi = h as usize;
            if hi >= self.cells.len() || self.marks[hi] {
                continue;
            }
            match &self.cells[hi] {
                Cell::Free(_) => continue, // stale register: ignore, never resurrect
                Cell::Str(JsStr::Flat(_)) => {}
                Cell::Str(JsStr::Rope(l, r, _)) => {
                    work.push(*l);
                    work.push(*r);
                }
                Cell::Obj(o) => {
                    if o.proto != NIL {
                        work.push(o.proto);
                    }
                    for v in &o.slots {
                        if v.is_heap() {
                            work.push(v.handle());
                        }
                    }
                    if let Kind::Array(a) = &o.kind {
                        for v in a {
                            if v.is_heap() {
                                work.push(v.handle());
                            }
                        }
                    }
                    if let Kind::Closure(_, e) = &o.kind {
                        if e.is_heap() {
                            work.push(e.handle());
                        }
                    }
                    if let Kind::Generator(g) = &o.kind {
                        work.extend(g.regs.iter().filter(|v| v.is_heap()).map(|v| v.handle()));
                    }
                    if let Kind::Proxy(t, h) = &o.kind {
                        work.extend([t, h].iter().filter(|v| v.is_heap()).map(|v| v.handle()));
                    }
                    if let Kind::Typed { buf, .. } = &o.kind {
                        work.push(buf.handle());
                    }
                    if let Kind::Iter { target, .. } = &o.kind {
                        if target.is_heap() {
                            work.push(target.handle());
                        }
                    }
                    for p in o.privates.iter().flat_map(|p| p.iter()) {
                        work.extend(
                            [p.value, p.set]
                                .iter()
                                .filter(|v| v.is_heap())
                                .map(|v| v.handle()),
                        );
                    }
                    if let Some(d) = &o.dict {
                        for v in &d.vals {
                            if v.is_heap() {
                                work.push(v.handle());
                            }
                        }
                    }
                }
            }
            self.marks[hi] = true;
        }
        let mut live = 0;
        for i in 0..self.cells.len() {
            if self.marks[i] {
                live += 1;
            } else if !matches!(self.cells[i], Cell::Free(_)) {
                self.cells[i] = Cell::Free(self.free);
                self.free = i as u32;
            }
        }
        self.allocs_since_gc = 0;
        self.threshold = (live * 2).max(200_000);
        self.collections += 1;
        live
    }
}
