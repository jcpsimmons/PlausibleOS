# Guestbook

A guestbook for a webring page, with no JavaScript. One Rust binary, standard library only.

```sh
cargo run --release -p guestbook -- --data guestbook.tsv
```

Then type `http://127.0.0.1:8094/` into Janus Navigator. Include the `http://`, or Navigator assumes HTTPS.

| Flag | Default | What it does |
|---|---|---|
| `--listen` | `127.0.0.1:8094` | Address to listen on |
| `--data` | `guestbook.tsv` | Where entries are kept, one per line |
| `--rate` | `3` | Signatures from one address in each window |
| `--window` | `600` | Window length in seconds |
| `--keep` | `500` | Entries kept. The newest 50 are shown |
| `--trust-proxy` | off | Take the client address from `X-Forwarded-For` |

A whole IPv6 `/48` gets four times one visitor's budget. Without `--trust-proxy`, one address can hold four connections at once. Each connection gets ten seconds in all.

Names stop at 32 characters and messages at 280. Everything a visitor types is escaped before it reaches a page.

## Putting it online

The server speaks plain HTTP, and Navigator only loads public sites over HTTPS. Put it behind a reverse proxy that handles TLS, keep it listening on 127.0.0.1, and add `--trust-proxy` so the rate limit sees your visitors. The proxy has to set `X-Forwarded-For`. An IPv6 `/64` counts as one visitor. The form uses relative addresses, so it works under a path if the path ends in a slash.

## Limits

* There's no moderation screen. Stop the server, delete the line from the data file, start it again.
* Signing is a GET request because that's what Navigator sends. The server refuses requests that ask for a picture, so an `img` tag can't sign for someone in most browsers. Another site can still link to a filled-in address. The rate limit is the backstop.
* The rate limit lives in memory and resets on restart.
* Run one server per data file.
