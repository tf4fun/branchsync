#[tokio::main]
async fn main() -> std::io::Result<()> {
    let addr = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "127.0.0.1:8080".into());
    let listener = tokio::net::TcpListener::bind(addr).await?;
    println!(
        "Reader listening on http://{}/bs/v1",
        listener.local_addr()?
    );
    axum::serve(listener, branchsync_demo::reader().router()).await
}
