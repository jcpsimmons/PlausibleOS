//! The WebAssembly side of the app host. wasmi interprets the module, so
//! nothing here writes executable memory or needs a JIT entitlement. Each
//! guest owns its engine: dropping the window frees the translated code too.
use super::{Manifest, Package, abi, io::Io};
use crate::gdi::Canvas;
use wasmi::{
    Caller, Config, EnforcedLimits, Engine, Extern, ExternType, FuncType, Linker, Module,
    ResourceLimiter, Store, TrapCode, TypedFunc, Val, ValType, errors::LimiterError,
};

/// Linear memory a guest may own.
pub const MEMORY_LIMIT: usize = 16 * 1024 * 1024;
/// Work allowed for one call into a guest. An instruction costs about one
/// unit. Host functions charge for the pixels and text they process.
pub const CALL_FUEL: u64 = 50_000_000;
const TABLE_LIMIT: usize = 10_000;

struct Host {
    io: Io,
    over_memory: bool,
}

impl ResourceLimiter for Host {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> Result<bool, LimiterError> {
        if desired > MEMORY_LIMIT {
            // Trap instead of returning -1. Most guests turn a refused
            // allocation into an anonymous abort a moment later.
            self.over_memory = true;
            return Err(LimiterError::ResourceLimiterDeniedAllocation);
        }
        Ok(true)
    }
    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> Result<bool, LimiterError> {
        Ok(desired <= TABLE_LIMIT)
    }
    fn instances(&self) -> usize {
        1
    }
    fn tables(&self) -> usize {
        4
    }
    fn memories(&self) -> usize {
        1
    }
}

fn engine() -> Engine {
    let mut config = Config::default();
    config
        .consume_fuel(true)
        .enforced_limits(EnforcedLimits::strict())
        .wasm_multi_memory(false)
        // An interpreter uses several calls for each one its script makes.
        // wasmi keeps guest frames on its own bounded stack, not on ours.
        .set_max_recursion_depth(10_000)
        .set_max_stack_height(8 << 20);
    Engine::new(&config)
}

fn signature(import: &abi::Import) -> FuncType {
    FuncType::new(
        import.params.iter().map(|_| ValType::I32),
        import.returns.then_some(ValType::I32),
    )
}

fn compile(manifest: &Manifest, wasm: &[u8]) -> Result<Module, String> {
    // Module::new also accepts the text format in some configurations.
    if !wasm.starts_with(b"\0asm") {
        return Err("app.wasm is not a WebAssembly module.".into());
    }
    let module = Module::new(&engine(), wasm).map_err(|e| format!("app.wasm: {e}"))?;
    for import in module.imports() {
        let full = format!("{}.{}", import.module(), import.name());
        let known = abi::IMPORTS
            .iter()
            .find(|i| import.module() == abi::MODULE && i.name == import.name())
            .ok_or_else(|| format!("app.wasm imports {full}, which PlausibleOS does not offer."))?;
        if !matches!(import.ty(), ExternType::Func(ty) if *ty == signature(known)) {
            return Err(format!("app.wasm imports {full} with the wrong type."));
        }
        if let Some(c) = known.capability
            && !manifest.has(c)
        {
            return Err(format!(
                "app.wasm imports {full}, but the manifest does not request the {} capability.",
                c.name()
            ));
        }
    }
    let i32s = |n| std::iter::repeat_n(ValType::I32, n);
    for (name, ty) in [
        ("pos_init", FuncType::new([], [])),
        ("pos_event", FuncType::new(i32s(5), i32s(1))),
        ("pos_draw", FuncType::new(i32s(2), [])),
    ] {
        if !matches!(module.get_export(name), Some(ExternType::Func(t)) if t == ty) {
            return Err(format!(
                "app.wasm must export {name} with the documented type."
            ));
        }
    }
    match module.get_export("memory") {
        Some(ExternType::Memory(m)) if m.minimum() <= (MEMORY_LIMIT / 65536) as u64 => Ok(module),
        Some(ExternType::Memory(_)) => {
            Err("app.wasm starts with more memory than an app may use.".into())
        }
        _ => Err("app.wasm must export its memory.".into()),
    }
}

/// Check a module without running any of it.
pub(super) fn validate(manifest: &Manifest, wasm: &[u8]) -> Result<(), String> {
    compile(manifest, wasm).map(|_| ())
}

fn host_call(
    mut caller: Caller<'_, Host>,
    op: abi::Op,
    args: &[Val],
    results: &mut [Val],
) -> Result<(), wasmi::Error> {
    let mut a = [0; 8];
    for (d, v) in a.iter_mut().zip(args) {
        *d = v.i32().unwrap_or(0);
    }
    // A start function can run before the export table is ready.
    let Some(Extern::Memory(memory)) = caller.get_export("memory") else {
        return Err(wasmi::Error::new("It has no memory yet."));
    };
    let (bytes, host) = memory.data_and_store_mut(&mut caller);
    let (result, cost) = host
        .io
        .call(op, &a[..args.len()], bytes)
        .map_err(wasmi::Error::new)?;
    let fuel = caller.get_fuel()?;
    if fuel < cost {
        caller.set_fuel(0)?;
        return Err(TrapCode::OutOfFuel.into());
    }
    caller.set_fuel(fuel - cost)?;
    if let Some(slot) = results.first_mut() {
        *slot = Val::I32(result);
    }
    Ok(())
}

pub(super) struct Guest {
    store: Store<Host>,
    event: TypedFunc<(i32, i32, i32, i32, i32), i32>,
    draw: TypedFunc<(i32, i32), ()>,
    /// Fuel used since the last call to `take_spent`.
    spent: u64,
}

impl Guest {
    /// Instantiate the module and run `pos_init`.
    pub fn start(package: &Package, io: Io) -> Result<Self, String> {
        let module = compile(&package.manifest, &package.wasm)?;
        let engine = module.engine().clone();
        let mut linker = Linker::<Host>::new(&engine);
        for import in abi::IMPORTS {
            let op = import.op;
            linker
                .func_new(
                    abi::MODULE,
                    import.name,
                    signature(import),
                    move |caller, args, results| host_call(caller, op, args, results),
                )
                .map_err(|e| e.to_string())?;
        }
        let mut store = Store::new(
            &engine,
            Host {
                io,
                over_memory: false,
            },
        );
        store.limiter(|host| host);
        store.set_fuel(CALL_FUEL).map_err(|e| e.to_string())?;
        let instance = match linker.instantiate_and_start(&mut store, &module) {
            Ok(instance) => instance,
            Err(e) => return Err(reason(&store, &e)),
        };
        let find = |e: wasmi::Error| e.to_string();
        let init = instance
            .get_typed_func::<(), ()>(&store, "pos_init")
            .map_err(find)?;
        let event = instance.get_typed_func(&store, "pos_event").map_err(find)?;
        let draw = instance.get_typed_func(&store, "pos_draw").map_err(find)?;
        if let Err(e) = init.call(&mut store, ()) {
            return Err(reason(&store, &e));
        }
        Ok(Self {
            store,
            event,
            draw,
            spent: 0,
        })
    }

    pub fn io(&self) -> &Io {
        &self.store.data().io
    }
    pub fn io_mut(&mut self) -> &mut Io {
        &mut self.store.data_mut().io
    }
    pub fn take_spent(&mut self) -> u64 {
        std::mem::take(&mut self.spent)
    }

    fn finish<T>(&mut self, result: Result<T, wasmi::Error>) -> Result<T, String> {
        self.spent += CALL_FUEL - self.store.get_fuel().unwrap_or(0).min(CALL_FUEL);
        result.map_err(|e| reason(&self.store, &e))
    }

    pub fn event(&mut self, kind: i32, a: [i32; 4]) -> Result<i32, String> {
        self.store.set_fuel(CALL_FUEL).map_err(|e| e.to_string())?;
        let result = self
            .event
            .call(&mut self.store, (kind, a[0], a[1], a[2], a[3]));
        self.finish(result)
    }

    pub fn draw(&mut self, canvas: Canvas) -> (Option<Canvas>, Result<(), String>) {
        let size = (canvas.w, canvas.h);
        self.io_mut().begin_paint(canvas);
        let result = self
            .store
            .set_fuel(CALL_FUEL)
            .and_then(|()| self.draw.call(&mut self.store, size));
        let result = self.finish(result);
        (self.io_mut().end_paint(), result)
    }
}

/// Describe a trap for the message box. Host functions supply sentences.
fn reason(store: &Store<Host>, e: &wasmi::Error) -> String {
    if store.data().over_memory {
        return format!(
            "It asked for more than {} MB of memory.",
            MEMORY_LIMIT / 1024 / 1024
        );
    }
    match e.as_trap_code() {
        Some(TrapCode::OutOfFuel) => "It ran for too long without returning to the desktop.".into(),
        Some(TrapCode::StackOverflow) => "It ran out of stack space.".into(),
        Some(code) => format!("It crashed: {}.", code.trap_message()),
        None => e.to_string(),
    }
}
