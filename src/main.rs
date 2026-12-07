use std::{error::Error, net::SocketAddr, path::PathBuf};

use capri::server;
use tokio::net::TcpListener;

mod x;

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("Capri failed: {error}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), Box<dyn Error>> {
    let args = std::env::args().collect::<Vec<_>>();
    if args.get(1).is_some_and(|argument| argument == "x") {
        return x::run(&args[2..]).await;
    }
    if args.get(1).is_some_and(|argument| argument == "review") {
        capri::review::run(&args[2..]).await?;
        return Ok(());
    }
    if args.get(1).is_some_and(|argument| argument == "team-server") {
        capri::team::run(&args[2..]).await?;
        return Ok(());
    }
    let access_token = parse_access_token(std::env::var("CAPRI_TOKEN").ok())?;
    let address = std::env::var("CAPRI_ADDR")
        .unwrap_or_else(|_| "127.0.0.1:8787".into())
        .parse::<SocketAddr>()?;
    let data_dir = server::default_data_dir()?;
    let web_dir = std::env::var_os("CAPRI_WEB_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("./web/dist"));
    let allowed_hosts = std::env::var("CAPRI_ALLOWED_HOSTS")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|host| !host.is_empty())
        .map(str::to_owned)
        .collect();
    let app = server::app(&data_dir, &web_dir, allowed_hosts, access_token).await?;
    let listener = TcpListener::bind(address).await?;
    println!("Capri listening on http://{address}");
    axum::serve(listener, app).await?;
    Ok(())
}

fn parse_access_token(value: Option<String>) -> Result<Option<String>, std::io::Error> {
    match value {
        Some(token) if token.trim().is_empty() => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "CAPRI_TOKEN is empty",
        )),
        value => Ok(value),
    }
}

#[cfg(test)]
mod tests {
    use super::parse_access_token;

    #[test]
    fn unset_access_token_disables_auth() {
        assert_eq!(parse_access_token(None).unwrap(), None);
    }

    #[test]
    fn empty_access_token_fails() {
        let error = parse_access_token(Some(" \t ".into())).unwrap_err();
        assert_eq!(error.to_string(), "CAPRI_TOKEN is empty");
    }
}
