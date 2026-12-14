//! Build a compact WebAssembly dictionary from the native UniDic-lite files.
//! Preserve trie, transition costs and token order. Intern only the fields
//! used by reading.rs, and verify every token against its source.
use std::{collections::HashMap, fs, path::Path};
fn word(data: &[u8], at: usize) -> usize {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize
}
fn cstr(data: &[u8], at: usize) -> &str {
    std::str::from_utf8(data[at..].split(|x| *x == 0).next().unwrap()).unwrap()
}
fn main() {
    let input = std::env::args().nth(1).unwrap();
    let output = std::env::args().nth(2).unwrap();
    let src = fs::read(Path::new(&input).join("sys.dic")).unwrap();
    assert_eq!(src.len(), 187680870);
    let start = 72 + word(&src, 24);
    let base = start + word(&src, 28);
    let mut out = src[..base].to_vec();
    let mut seen = HashMap::new();
    for p in (start..base).step_by(16) {
        let f = cstr(&src, base + word(&src, p + 8));
        let particle = f.starts_with("助詞,");
        let kana = f.split(',').nth(17).unwrap_or("*");
        let offset = *seen.entry((particle, kana)).or_insert_with(|| {
            let off = (out.len() - base) as u32;
            if particle {
                out.extend_from_slice("助詞".as_bytes())
            }
            out.push(b',');
            out.extend_from_slice(kana.as_bytes());
            out.push(0);
            off
        });
        out[p + 8..p + 12].copy_from_slice(&offset.to_le_bytes());
        let packed = cstr(&out, base + word(&out, p + 8));
        assert_eq!(packed.starts_with("助詞,"), particle);
        assert_eq!(packed.split(',').nth(1), Some(kana));
    }
    out[..4].copy_from_slice(b"KK01");
    let len = (out.len() - base) as u32;
    out[32..36].copy_from_slice(&len.to_le_bytes());
    println!(
        "Verified {} tokens, {} shared records, {} bytes",
        (base - start) / 16,
        seen.len(),
        out.len()
    );
    fs::write(Path::new(&output).join("readings.bin"), out).unwrap();
}
