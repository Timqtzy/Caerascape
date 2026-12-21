//! A separate runtime for each live project. No module loader, host IO or DOM.
use super::*;
use rquickjs::{CatchResultExt, Context, Runtime};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};
pub struct Script {
    context: Context,
    deadline: Rc<Cell<Instant>>,
}
impl Script {
    pub fn open(source: String) -> R<Self> {
        let rt = Runtime::new().map_err(err)?;
        rt.set_memory_limit(48 * 1024 * 1024);
        rt.set_max_stack_size(768 * 1024);
        let deadline = Rc::new(Cell::new(Instant::now() + Duration::from_secs(2)));
        let clock = deadline.clone();
        rt.set_interrupt_handler(Some(Box::new(move || Instant::now() > clock.get())));
        let context = Context::full(&rt).map_err(err)?;
        context.with(|ctx| {
            ctx.eval::<(), _>(source)
                .catch(&ctx)
                .map_err(|e| format!("Loading script: {e:?}"))
        })?;
        Ok(Self { context, deadline })
    }
    pub fn tick<T: serde::de::DeserializeOwned>(&self, input: impl serde::Serialize) -> R<T> {
        self.deadline
            .set(Instant::now() + Duration::from_millis(45));
        let raw = serde_json::to_string(&input).map_err(err)?;
        let data = self.context.with(|ctx| {
            let f: rquickjs::Function = ctx.globals().get("__tick").map_err(err)?;
            f.call::<_, String>((raw,))
                .catch(&ctx)
                .map_err(|e| format!("Updating script: {e:?}"))
        })?;
        serde_json::from_str(&data).map_err(err)
    }
}
