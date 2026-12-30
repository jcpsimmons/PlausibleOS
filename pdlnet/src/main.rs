use pdlnet::{Config, Server, Tls, open_store};
use std::{
    io::{IsTerminal, Read},
    net::SocketAddr,
    path::PathBuf,
    process::ExitCode,
};

const USAGE: &str = "PDL Net, the PlausibleOS bulletin board

  pdlnet serve [OPTIONS]        Answer calls until Control+C
  pdlnet promote HANDLE         Make an account a sysop
  pdlnet demote HANDLE          Take that back
  pdlnet password HANDLE        Set a password, read from standard input

  --data FILE         Database (default pdlnet.db)
  --listen ADDR       Telnet address (default 127.0.0.1:2323, or none with --tls)
  --tls ADDR          Encrypted address, such as 0.0.0.0:992
  --cert FILE         Certificate chain in PEM
  --key FILE          Private key in PEM
  --allow-plain       Permit unencrypted telnet beyond this computer";

struct Options {
    words: Vec<String>,
    data: PathBuf,
    listen: Option<SocketAddr>,
    tls: Option<SocketAddr>,
    cert: Option<PathBuf>,
    key: Option<PathBuf>,
    plain: bool,
}

fn options(args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut o = Options {
        words: vec![],
        data: "pdlnet.db".into(),
        listen: None,
        tls: None,
        cert: None,
        key: None,
        plain: false,
    };
    let mut args = args;
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or(format!("{a} needs a value."));
        let address = |s: String| {
            s.parse::<SocketAddr>()
                .map_err(|_| format!("{s} is not an address like 127.0.0.1:2323."))
        };
        match a.as_str() {
            "--data" => o.data = value()?.into(),
            "--listen" => o.listen = Some(address(value()?)?),
            "--tls" => o.tls = Some(address(value()?)?),
            "--cert" => o.cert = Some(value()?.into()),
            "--key" => o.key = Some(value()?.into()),
            "--allow-plain" => o.plain = true,
            "--help" | "-h" => return Err(USAGE.into()),
            s if s.starts_with('-') => return Err(format!("Unknown option {s}.\n\n{USAGE}")),
            _ => o.words.push(a),
        }
    }
    Ok(o)
}

fn serve(o: Options) -> Result<(), String> {
    let tls = match (o.tls, o.cert, o.key) {
        (None, None, None) => None,
        (Some(listen), Some(cert), Some(key)) => Some(Tls { listen, cert, key }),
        _ => return Err("--tls, --cert and --key go together.".into()),
    };
    let listen = match o.listen {
        None if tls.is_none() => Some(([127, 0, 0, 1], 2323).into()),
        other => other,
    };
    if listen.is_some_and(|a| !a.ip().is_loopback()) && !o.plain {
        return Err("Telnet sends passwords in the clear. Use --tls, keep --listen on 127.0.0.1, or add --allow-plain if you accept that.".into());
    }
    let server = Server::start(Config {
        data: Some(o.data),
        listen,
        tls,
        ..Config::default()
    })
    .map_err(|e| e.to_string())?;
    if let Some(a) = server.address {
        println!("PDL Net answers telnet on {a}")
    }
    if let Some(a) = server.tls_address {
        println!("PDL Net answers TLS on {a}")
    }
    // SQLite's journal makes an abrupt exit safe.
    loop {
        std::thread::park()
    }
}

fn run() -> Result<(), String> {
    let o = options(std::env::args().skip(1))?;
    let words: Vec<_> = o.words.iter().map(String::as_str).collect();
    match words[..] {
        [] | ["serve"] => serve(o),
        [verb @ ("promote" | "demote" | "password"), handle] => {
            if !o.data.exists() {
                return Err(format!("There is no database at {}.", o.data.display()));
            }
            let store = open_store(&o.data).map_err(|e| e.to_string())?;
            let user = store
                .user(handle)
                .map_err(|e| e.to_string())?
                .ok_or("Nobody has that handle.")?;
            if verb == "password" {
                if std::io::stdin().is_terminal() {
                    eprintln!("Type the new password, then Enter and Control+D. It will show.")
                }
                let mut text = String::new();
                std::io::stdin()
                    .take(1024)
                    .read_to_string(&mut text)
                    .map_err(|e| e.to_string())?;
                let text = text.trim_end_matches(['\r', '\n']);
                store
                    .set_hash(user.id, &pdlnet::password_hash(&user.handle, text)?)
                    .map_err(|e| e.to_string())?;
            } else {
                store
                    .set_sysop(user.id, verb == "promote")
                    .map_err(|e| e.to_string())?;
            }
            store
                .note("console", &format!("{verb} {}", user.handle))
                .map_err(|e| e.to_string())?;
            println!("Done.");
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
