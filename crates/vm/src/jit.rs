//! Tiered hot-path JIT infrastructure for the NyawitDroid DEX VM (Fase 6).
//!
//! Tracks method invocation counts, promotes hot methods past a configurable
//! threshold into an optimized typed register IR (constant folding + dead-move
//! elimination), and exposes a pluggable `JitCompilerBackend` trait where a
//! Cranelift machine-code backend attaches without changing VM dispatch.
//! The pure interpreter remains available as the safe fallback mode (ADR-1).

use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IrOp {
    ConstI32 { dst: u16, val: i32 },
    Move { dst: u16, src: u16 },
    AddI32 { dst: u16, a: u16, b: u16 },
    SubI32 { dst: u16, a: u16, b: u16 },
    MulI32 { dst: u16, a: u16, b: u16 },
    ReturnI32 { src: u16 },
    ReturnVoid,
}

#[derive(Debug, Clone)]
pub struct CompiledMethod {
    pub key: String,
    pub ops: Vec<IrOp>,
    pub folded_constants: usize,
    pub removed_moves: usize,
}

/// Pluggable machine-code backend (e.g. Cranelift in native-JIT builds).
pub trait JitCompilerBackend {
    fn name(&self) -> &'static str;
    fn compile(&mut self, key: &str, ir: &[IrOp]) -> Option<CompiledMethod>;
}

/// Default portable IR optimizing backend (safe on all OSes without JIT entitlements).
#[derive(Debug, Default)]
pub struct OptimizingIrBackend;

impl JitCompilerBackend for OptimizingIrBackend {
    fn name(&self) -> &'static str {
        "nyawit-ir-opt"
    }

    fn compile(&mut self, key: &str, ir: &[IrOp]) -> Option<CompiledMethod> {
        let mut consts: HashMap<u16, i32> = HashMap::new();
        let mut ops: Vec<IrOp> = Vec::with_capacity(ir.len());
        let mut folded_constants = 0usize;
        let mut removed_moves = 0usize;

        for op in ir {
            match *op {
                IrOp::ConstI32 { dst, val } => {
                    consts.insert(dst, val);
                    ops.push(IrOp::ConstI32 { dst, val });
                }
                IrOp::Move { dst, src } => {
                    if dst == src {
                        removed_moves += 1;
                        continue;
                    }
                    if let Some(&v) = consts.get(&src) {
                        consts.insert(dst, v);
                        ops.push(IrOp::ConstI32 { dst, val: v });
                        folded_constants += 1;
                    } else {
                        consts.remove(&dst);
                        ops.push(IrOp::Move { dst, src });
                    }
                }
                IrOp::AddI32 { dst, a, b } => {
                    if let (Some(&va), Some(&vb)) = (consts.get(&a), consts.get(&b)) {
                        let v = va.wrapping_add(vb);
                        consts.insert(dst, v);
                        ops.push(IrOp::ConstI32 { dst, val: v });
                        folded_constants += 1;
                    } else {
                        consts.remove(&dst);
                        ops.push(IrOp::AddI32 { dst, a, b });
                    }
                }
                IrOp::SubI32 { dst, a, b } => {
                    if let (Some(&va), Some(&vb)) = (consts.get(&a), consts.get(&b)) {
                        let v = va.wrapping_sub(vb);
                        consts.insert(dst, v);
                        ops.push(IrOp::ConstI32 { dst, val: v });
                        folded_constants += 1;
                    } else {
                        consts.remove(&dst);
                        ops.push(IrOp::SubI32 { dst, a, b });
                    }
                }
                IrOp::MulI32 { dst, a, b } => {
                    if let (Some(&va), Some(&vb)) = (consts.get(&a), consts.get(&b)) {
                        let v = va.wrapping_mul(vb);
                        consts.insert(dst, v);
                        ops.push(IrOp::ConstI32 { dst, val: v });
                        folded_constants += 1;
                    } else {
                        consts.remove(&dst);
                        ops.push(IrOp::MulI32 { dst, a, b });
                    }
                }
                other => ops.push(other),
            }
        }

        Some(CompiledMethod {
            key: key.to_string(),
            ops,
            folded_constants,
            removed_moves,
        })
    }
}

/// Execute a compiled IR method on integer registers.
pub fn execute_ir(compiled: &CompiledMethod, regs: &mut [i32]) -> Option<i32> {
    for op in &compiled.ops {
        match *op {
            IrOp::ConstI32 { dst, val } => {
                if let Some(slot) = regs.get_mut(dst as usize) {
                    *slot = val;
                }
            }
            IrOp::Move { dst, src } => {
                let v = *regs.get(src as usize).unwrap_or(&0);
                if let Some(slot) = regs.get_mut(dst as usize) {
                    *slot = v;
                }
            }
            IrOp::AddI32 { dst, a, b } => {
                let va = *regs.get(a as usize).unwrap_or(&0);
                let vb = *regs.get(b as usize).unwrap_or(&0);
                if let Some(slot) = regs.get_mut(dst as usize) {
                    *slot = va.wrapping_add(vb);
                }
            }
            IrOp::SubI32 { dst, a, b } => {
                let va = *regs.get(a as usize).unwrap_or(&0);
                let vb = *regs.get(b as usize).unwrap_or(&0);
                if let Some(slot) = regs.get_mut(dst as usize) {
                    *slot = va.wrapping_sub(vb);
                }
            }
            IrOp::MulI32 { dst, a, b } => {
                let va = *regs.get(a as usize).unwrap_or(&0);
                let vb = *regs.get(b as usize).unwrap_or(&0);
                if let Some(slot) = regs.get_mut(dst as usize) {
                    *slot = va.wrapping_mul(vb);
                }
            }
            IrOp::ReturnI32 { src } => {
                return Some(*regs.get(src as usize).unwrap_or(&0));
            }
            IrOp::ReturnVoid => return None,
        }
    }
    None
}

#[derive(Debug, Default, Clone)]
pub struct JitStats {
    pub hot_hits: u64,
    pub compiled_methods: usize,
    pub jit_calls: u64,
    pub interpreter_fallbacks: u64,
}

pub struct HotMethodJit {
    pub enabled: bool,
    pub threshold: u32,
    counts: HashMap<String, u32>,
    compiled: HashMap<String, CompiledMethod>,
    backend: Box<dyn JitCompilerBackend>,
    pub stats: JitStats,
}

impl Default for HotMethodJit {
    fn default() -> Self {
        Self::new(true, 16)
    }
}

impl HotMethodJit {
    pub fn new(enabled: bool, threshold: u32) -> Self {
        Self {
            enabled,
            threshold,
            counts: HashMap::new(),
            compiled: HashMap::new(),
            backend: Box::new(OptimizingIrBackend),
            stats: JitStats::default(),
        }
    }

    pub fn backend_name(&self) -> &'static str {
        self.backend.name()
    }

    /// Record a method call; returns `true` when it crosses the hot threshold.
    pub fn record_call(&mut self, key: &str) -> bool {
        if !self.enabled {
            self.stats.interpreter_fallbacks += 1;
            return false;
        }
        let count = self.counts.entry(key.to_string()).or_insert(0);
        *count = count.saturating_add(1);
        if *count >= self.threshold {
            self.stats.hot_hits += 1;
            return true;
        }
        false
    }

    pub fn compile_if_hot(&mut self, key: &str, ir: &[IrOp]) -> Option<&CompiledMethod> {
        if !self.enabled {
            return None;
        }
        if !self.compiled.contains_key(key) {
            let compiled = self.backend.compile(key, ir)?;
            self.compiled.insert(key.to_string(), compiled);
            self.stats.compiled_methods = self.compiled.len();
        }
        self.compiled.get(key)
    }

    pub fn run_compiled(&mut self, key: &str, regs: &mut [i32]) -> Option<Option<i32>> {
        if !self.enabled {
            self.stats.interpreter_fallbacks += 1;
            return None;
        }
        let compiled = self.compiled.get(key)?;
        self.stats.jit_calls += 1;
        Some(execute_ir(compiled, regs))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_constants_removes_dead_moves_and_executes() {
        let ir = vec![
            IrOp::ConstI32 { dst: 0, val: 20 },
            IrOp::ConstI32 { dst: 1, val: 22 },
            IrOp::Move { dst: 1, src: 1 }, // dead self-move
            IrOp::AddI32 { dst: 2, a: 0, b: 1 },
            IrOp::ReturnI32 { src: 2 },
        ];
        let mut jit = HotMethodJit::new(true, 3);
        assert!(!jit.record_call("LCalc;|add|()I"));
        assert!(!jit.record_call("LCalc;|add|()I"));
        assert!(jit.record_call("LCalc;|add|()I"));

        let compiled = jit.compile_if_hot("LCalc;|add|()I", &ir).unwrap();
        assert_eq!(compiled.folded_constants, 1);
        assert_eq!(compiled.removed_moves, 1);

        let mut regs = [0i32; 4];
        assert_eq!(
            jit.run_compiled("LCalc;|add|()I", &mut regs),
            Some(Some(42))
        );
        assert_eq!(jit.stats.jit_calls, 1);
    }

    #[test]
    fn interpreter_fallback_when_disabled() {
        let mut jit = HotMethodJit::new(false, 1);
        assert!(!jit.record_call("LFoo;|bar|()V"));
        assert_eq!(jit.stats.interpreter_fallbacks, 1);
    }
}
