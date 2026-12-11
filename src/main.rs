// Teltonika server: qurilmalar uchun TCP + web panel.
//
// Ishga tushirish: cargo run -- 5027 8080
//   5027 - qurilmalar ulanadigan TCP port
//   8080 - web panel: http://localhost:8080

use std::sync::Arc;

use tokio::net::TcpListener;

use teltonika_parser::server::state::AppState;
use teltonika_parser::server::{device, web};

type BoxError = Box<dyn std::error::Error + Send + Sync>;

#[tokio::main]
async fn main() -> Result<(), BoxError> {
    let mut args = std::env::args().skip(1);
    let tcp_port = args.next().unwrap_or_else(|| "5027".into());
    let http_port = args.next().unwrap_or_else(|| "8080".into());

    let state = Arc::new(AppState::new());

    let devices = TcpListener::bind(format!("0.0.0.0:{tcp_port}")).await?;
    let http = TcpListener::bind(format!("0.0.0.0:{http_port}")).await?;
    eprintln!("Qurilmalar uchun TCP: 0.0.0.0:{tcp_port}");
    eprintln!("Web panel: http://localhost:{http_port}");

    let tcp_state = state.clone();
    tokio::spawn(async move {
        loop {
            match devices.accept().await {
                Ok((stream, addr)) => {
                    tokio::spawn(device::handle(stream, addr, tcp_state.clone()));
                }
                Err(e) => tcp_state.log(format!("accept xatosi: {e}")),
            }
        }
    });

    axum::serve(http, web::router(state)).await?;
    Ok(())
}
