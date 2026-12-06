//! A fresh, fuel-limited WebAssembly instance per document. The only useful
//! WASI calls are argv and bounded stdout; the guest has no host handles.
use scraper::{Html, Selector};
use std::{collections::BTreeMap, io::Read, sync::OnceLock};
use wasmi::{
    Caller, Config, Engine, Extern, ExternType, Linker, Module, Store, StoreLimits,
    StoreLimitsBuilder, Val,
};

struct Guest {
    args: Vec<Vec<u8>>,
    output: Vec<u8>,
    limits: StoreLimits,
}
fn run(source: String) -> Option<Vec<u8>> {
    static RUNTIME: OnceLock<Option<(Engine, Module)>> = OnceLock::new();
    let (engine, module) = RUNTIME
        .get_or_init(|| {
            let mut cfg = Config::default();
            cfg.consume_fuel(true);
            let engine = Engine::new(&cfg);
            let compressed = include_bytes!(concat!(env!("OUT_DIR"), "/qjs-wasi.wasm.deflate"));
            let mut decoder = flate2::read::DeflateDecoder::new(compressed.as_slice());
            let mut wasm = Vec::with_capacity(1_600_000);
            decoder.read_to_end(&mut wasm).ok()?;
            let m = Module::new(&engine, wasm.as_slice()).ok()?;
            Some((engine, m))
        })
        .as_ref()?;
    let args = ["qjs".into(), "-e".into(), source]
        .into_iter()
        .map(|mut a: String| {
            a.push('\0');
            a.into_bytes()
        })
        .collect();
    let mut store = Store::new(
        engine,
        Guest {
            args,
            output: vec![],
            limits: StoreLimitsBuilder::new()
                .memory_size(32 << 20)
                .table_elements(16384)
                .build(),
        },
    );
    store.limiter(|s| &mut s.limits);
    store.set_fuel(30_000_000).ok()?;
    let mut linker = Linker::new(engine);
    for import in module.imports() {
        let ExternType::Func(ty) = import.ty() else {
            return None;
        };
        if import.module() != "wasi_snapshot_preview1" {
            return None;
        }
        let name = import.name().to_owned();
        linker
            .func_new(
                import.module(),
                import.name(),
                ty.clone(),
                move |mut caller: Caller<'_, Guest>, a, r| {
                    let err = || wasmi::Error::new("Invalid guest buffer");
                    let arg = |i: usize| {
                        a.get(i)
                            .and_then(Val::i32)
                            .map(|x| x as u32 as usize)
                            .ok_or_else(err)
                    };
                    let mem = caller
                        .get_export("memory")
                        .and_then(Extern::into_memory)
                        .ok_or_else(err)?;
                    let result = match name.as_str() {
                        "environ_sizes_get" => {
                            for i in 0..2 {
                                mem.write(&mut caller, arg(i)?, &[0; 4])
                                    .map_err(|_| err())?;
                            }
                            0
                        }
                        "environ_get" => 0,
                        "fd_prestat_get" | "fd_fdstat_get" | "fd_close" => 8,
                        "clock_time_get" => {
                            mem.write(&mut caller, arg(2)?, &[0; 8])
                                .map_err(|_| err())?;
                            0
                        }
                        "args_sizes_get" => {
                            let count = caller.data().args.len() as u32;
                            let bytes =
                                caller.data().args.iter().map(Vec::len).sum::<usize>() as u32;
                            mem.write(&mut caller, arg(0)?, &count.to_le_bytes())
                                .map_err(|_| err())?;
                            mem.write(&mut caller, arg(1)?, &bytes.to_le_bytes())
                                .map_err(|_| err())?;
                            0
                        }
                        "args_get" => {
                            let mut pos = arg(1)?;
                            for (i, value) in caller.data().args.clone().iter().enumerate() {
                                mem.write(
                                    &mut caller,
                                    arg(0)? + 4 * i,
                                    &(pos as u32).to_le_bytes(),
                                )
                                .map_err(|_| err())?;
                                mem.write(&mut caller, pos, value).map_err(|_| err())?;
                                pos += value.len();
                            }
                            0
                        }
                        "fd_write" => {
                            let fd = arg(0)?;
                            if fd != 1 && fd != 2 {
                                return Err(err());
                            }
                            let mut total = 0usize;
                            if arg(2)? > 128 {
                                return Err(err());
                            }
                            for i in 0..arg(2)? {
                                let mut v = [0; 8];
                                mem.read(&caller, arg(1)? + i * 8, &mut v)
                                    .map_err(|_| err())?;
                                let addr = u32::from_le_bytes(v[..4].try_into().unwrap()) as usize;
                                let n = u32::from_le_bytes(v[4..].try_into().unwrap()) as usize;
                                if n > 262144 || caller.data().output.len() + n > 262144 {
                                    return Err(err());
                                }
                                if fd == 1 {
                                    let bytes = mem
                                        .data(&caller)
                                        .get(addr..addr + n)
                                        .ok_or_else(err)?
                                        .to_vec();
                                    caller.data_mut().output.extend(bytes);
                                }
                                total += n;
                            }
                            mem.write(&mut caller, arg(3)?, &(total as u32).to_le_bytes())
                                .map_err(|_| err())?;
                            0
                        }
                        "proc_exit" => return Err(wasmi::Error::i32_exit(arg(0)? as i32)),
                        _ => 52, // WASI ENOSYS; no filesystem, clock, sleep, env or sockets.
                    };
                    if let Some(v) = r.first_mut() {
                        *v = Val::I32(result);
                    }
                    Ok(())
                },
            )
            .ok()?;
    }
    let instance = linker
        .instantiate(&mut store, module)
        .ok()?
        .start(&mut store)
        .ok()?;
    let start = instance.get_typed_func::<(), ()>(&store, "_start").ok()?;
    if let Err(err) = start.call(&mut store, ()) {
        if err.i32_exit_status() != Some(0) {
            return None;
        }
    }
    Some(store.data().output.clone())
}

pub fn changes(dom: &Html, assets: &crate::assets::Assets) -> BTreeMap<String, String> {
    static SCRIPT_SEL: OnceLock<Selector> = OnceLock::new();
    let empty = BTreeMap::new();
    let script_sel = SCRIPT_SEL.get_or_init(|| Selector::parse("script").unwrap());
    let mut scripts = Vec::new();
    let mut bytes = 0;
    for el in dom.select(script_sel) {
        if !matches!(
            el.attr("type").unwrap_or("").trim(),
            "" | "application/javascript" | "text/javascript"
        ) {
            continue;
        }
        let s = if el.attr("src").is_some() {
            let Some(text) = assets.get(&el.id()) else {
                continue;
            };
            text.clone()
        } else {
            el.text().collect::<String>()
        };
        bytes += s.len();
        if bytes > 65536 || scripts.len() >= 32 {
            return empty;
        }
        scripts.push(s);
    }
    evaluate(dom, &scripts, &empty).0
}

pub fn evaluate(
    dom: &Html,
    scripts: &[String],
    prior: &BTreeMap<String, String>,
) -> (BTreeMap<String, String>, Option<String>) {
    if scripts.is_empty() {
        return Default::default();
    }
    static ID_SEL: OnceLock<Selector> = OnceLock::new();
    let id_sel = ID_SEL.get_or_init(|| Selector::parse("[id]").unwrap());
    let mut ids = BTreeMap::new();
    let mut size = 0;
    for e in dom.select(id_sel).take(256) {
        let id = e.attr("id").unwrap();
        if id.len() > 256 {
            continue;
        }
        let value = prior
            .get(id)
            .cloned()
            .unwrap_or_else(|| e.text().collect::<String>());
        size += value.len();
        if size > 65536 {
            break;
        }
        ids.entry(id).or_insert(value);
    }
    let source = format!(
        r#"(()=>{{const initial=JSON.parse({}), nodes=new Map(), updates=new Map(), output=print;
    for(const [id,text] of Object.entries(initial)) nodes.set(id,{{get textContent(){{return updates.get(id)??text}},set textContent(s){{updates.set(id,String(s))}}}});
    globalThis.window=globalThis;
    const body={{style:{{}}}};
    globalThis.document={{body,getElementById:id=>nodes.get(String(id))??null,querySelector:s=>s==='body'?body:s.startsWith('#')?(nodes.get(s.slice(1))??null):null}};
    for(const script of {}){{try{{(0,eval)(script)}}catch{{}}}}
    output(JSON.stringify([Object.fromEntries(updates),typeof body.style.border==='string'?body.style.border:null]));}})()"#,
        serde_json::to_string(&serde_json::to_string(&ids).unwrap()).unwrap(),
        serde_json::to_string(&scripts).unwrap()
    );
    run(source)
        .and_then(|out| serde_json::from_slice(&out).ok())
        .unwrap_or_default()
}
