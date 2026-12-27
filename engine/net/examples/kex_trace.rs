//! PQC.1 live gate: fetch a Cloudflare /cdn-cgi/trace through the real manuk_net stack and print its kex= line.
//!   kex_trace <url>
fn main() {
    let url = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "https://pq.cloudflareresearch.com/cdn-cgi/trace".into());
    let r = manuk_net::runtime()
        .block_on(manuk_net::fetch(&url))
        .expect("fetch");
    let body = String::from_utf8_lossy(&r.body);
    for l in body
        .lines()
        .filter(|l| l.starts_with("kex=") || l.starts_with("http=") || l.starts_with("tls="))
    {
        println!("{l}");
    }
}
