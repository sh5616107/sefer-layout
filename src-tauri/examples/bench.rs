fn main() {
    let p = std::env::args().nth(1).expect("path");
    match typeset_ui_lib::debug_bench(std::path::Path::new(&p)) {
        Ok(v) => v.iter().for_each(|l| println!("{l}")),
        Err(e) => eprintln!("error: {e}"),
    }
}
