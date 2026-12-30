use guestbook::{Book, Config, serve};
use std::{net::TcpListener, process::ExitCode, time::Duration};

const USAGE: &str = "guestbook [--listen ADDRESS] [--data FILE] [--rate N] [--window SECONDS]
          [--keep N] [--trust-proxy]

Listens on 127.0.0.1:8094 and keeps entries in guestbook.tsv unless told otherwise.";

fn run() -> Result<(), String> {
    let mut listen = "127.0.0.1:8094".to_owned();
    let mut config = Config {
        data: Some("guestbook.tsv".into()),
        ..Config::default()
    };
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or(format!("{flag} needs a value."));
        let number = |text: String| text.parse::<usize>().map_err(|_| "Not a number.");
        match flag.as_str() {
            "--listen" => listen = value()?,
            "--data" => config.data = Some(value()?.into()),
            "--rate" => config.rate = number(value()?)?,
            "--window" => config.window = Duration::from_secs(number(value()?)? as u64),
            "--keep" => config.keep = number(value()?)?,
            "--trust-proxy" => config.trust_proxy = true,
            _ => return Err(USAGE.into()),
        }
    }
    let book = Book::new(config).map_err(|e| format!("Could not read the guestbook: {e}"))?;
    let listener = TcpListener::bind(&listen).map_err(|e| format!("{listen}: {e}"))?;
    println!(
        "Guestbook on http://{}/",
        listener.local_addr().map_err(|e| e.to_string())?
    );
    serve(listener, book).map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}
