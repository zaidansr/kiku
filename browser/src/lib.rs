//! Browser build of the native Rust tokenizer. No audio, network or IPC.
#[path = "../../src/reading.rs"]
mod reading;
mod dialogue;
use std::cell::RefCell;
#[derive(Default)]
struct Engine {
    dic: Vec<u8>,
    cost: Vec<u8>,
    source: Vec<u8>,
    result: String,
    reader: Option<reading::Reader>,
}
thread_local! {static ENGINE:RefCell<Engine>=RefCell::new(Engine::default());}
#[no_mangle]
pub extern "C" fn buffer(slot: u32, n: usize) -> *mut u8 {
    ENGINE.with_borrow_mut(|e| {
        let b = match slot {
            0 => &mut e.dic,
            1 => &mut e.cost,
            _ => &mut e.source,
        };
        b.resize(n, 0);
        b.as_mut_ptr()
    })
}
#[no_mangle]
pub extern "C" fn init() -> bool {
    ENGINE.with_borrow_mut(|e| {
        e.reader =
            reading::Reader::from_parts(std::mem::take(&mut e.dic), std::mem::take(&mut e.cost))
                .ok();
        e.reader.is_some()
    })
}
#[no_mangle]
pub extern "C" fn convert() -> usize {
    ENGINE.with_borrow_mut(|e| {
        let s = std::str::from_utf8(&e.source).unwrap_or("");
        e.result.clear();
        if let Some(r) = &e.reader {
            let words = r.words(s);
            for [jp, hi, ro,en] in &words {
                e.result.push_str(jp);
                e.result.push('\t');
                e.result.push_str(hi);
                e.result.push('\t');
                e.result.push_str(ro);
                e.result.push('\t');
                e.result.push_str(en);
                e.result.push('\n');
            }
            if let Some(parts) = dialogue::translate(&words, s) {
                use std::fmt::Write;
                for (text, index) in parts {
                    let _ = writeln!(e.result, "@\t{index}\t{text}");
                }
            }
        }
        e.result.len()
    })
}
#[no_mangle]
pub extern "C" fn output() -> *const u8 {
    ENGINE.with_borrow(|e| e.result.as_ptr())
}
