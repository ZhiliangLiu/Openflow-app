use wasmtime::{Config, Engine, ResourceLimiter};

pub mod fixture_bindings {
    wasmtime::component::bindgen!({
        path: "wit",
        world: "spike-fixture-plugin",
        imports: { default: async | trappable },
        exports: { default: async },
    });
}

pub mod node_action_bindings {
    wasmtime::component::bindgen!({
        path: "wit",
        world: "node-action-plugin",
        imports: { default: async | trappable },
        exports: { default: async },
    });
}

pub mod settings_bindings {
    wasmtime::component::bindgen!({
        path: "wit",
        world: "settings-page-plugin",
        imports: { default: async | trappable },
        exports: { default: async },
    });
}

pub const FUEL_PER_CALL: u64 = 10_000_000;

pub const PAGE_SIZE: usize = 64 * 1024;

pub fn engine() -> wasmtime::Result<Engine> {
    let mut config = Config::new();
    config.wasm_component_model(true);
    config.consume_fuel(true);
    config.epoch_interruption(true);
    config.max_wasm_stack(1024 * 1024);
    Engine::new(&config)
}

pub struct MemoryLimiter {
    memory_bytes: usize,
    table_elements: usize,
}

impl MemoryLimiter {
    pub fn new(memory_bytes: usize, table_elements: usize) -> Self {
        Self {
            memory_bytes,
            table_elements,
        }
    }
}

impl ResourceLimiter for MemoryLimiter {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        Ok(desired <= self.memory_bytes && maximum.is_none_or(|maximum| desired <= maximum))
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        Ok(desired <= self.table_elements && maximum.is_none_or(|maximum| desired <= maximum))
    }
}
