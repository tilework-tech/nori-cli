use nori_acp_router::{BackendSelect, RouterOptions, run};
fn main() {
    let options = RouterOptions {
        backend: BackendSelect::Cloud { org: std::env::args().last(), onboard: false },
        config_dir: std::env::var_os("HOME").unwrap().into(),
    };
    if let Err(error) = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(run(options)) {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
