# PDL Net

PDL Net is a bulletin board for PlausibleOS. Terminal calls it over a network connection, and any ordinary telnet BBS client can call it too. It has message boards with threads, private mail, a one line wall, a list of who is online and net send, which puts a message box on another PlausibleOS desktop.

There is no public node yet. The phone book entry points at your own Mac, so start a board first.

![The PDL Net login screen in Terminal](screenshots/PdlNetLogin.png)

## Connect

Start a board from the repository root.

```sh
cargo run --release -p pdlnet -- serve
```

In PlausibleOS:

1. Open **Accessories → Terminal**.
2. Choose **Phone → Dial**. The first call goes to PDL Net at `localhost:2323`.
3. Type `NEW` to make an account, or type your handle to log in.
4. Press **G** at the main menu to log off, or choose **Phone → Hangup**.

To call another board, choose **Settings → Phone Number**, type a name and an address, then press **OK**. OK saves the entry and dials it.

![The Phone Number dialog](screenshots/PdlNetPhone.png)

| Address | What Terminal does |
|---|---|
| `localhost`, `10.0.0.5`, `mybox`, `mybox.local` | Plain telnet on port 23 |
| `bbs.example.com`, any public IP address | TLS on port 992. It never falls back to plain telnet. |
| `tls://mybox:9000` | TLS, whatever the name looks like |

Add `:port` to use a different port. Terminal decides from the address you typed, before it asks DNS. A dotted name gets TLS even when it resolves to a machine in your house. Most old public boards only speak plain telnet, so Terminal cannot call them.

While a call is up, Control keys go to the board and Command keys stay with the Mac. The scroll bar reaches back 1,000 lines.

From another client, use the same address.

```sh
telnet localhost 2323
```

The board asks what kind of terminal you have. SyncTERM and other ANSI clients get code page 437 and color. A modern terminal gets UTF-8. A client that does not answer gets plain ASCII. **Your account → Text** changes it for that call.

## Net send

Choose **Net send** at the main menu, type a handle and a message. If the other person called from PlausibleOS, a message box opens on their desktop. Other clients print the message at the next prompt. **Your account → Do not disturb** turns it off for that call. In Terminal, **Settings → Message Boxes** keeps messages inside the window.

![A net send message box](screenshots/PdlNetSend.png)

## Run your own node

Build one binary and copy it where you want it.

```sh
cargo build --release -p pdlnet
target/release/pdlnet serve --data /path/to/pdlnet.db
```

The database is one SQLite file, plus the two journal files SQLite keeps beside it while the board runs. Only your user can read it, and the board sets that again each time it starts, in case you restored a copy. Back up all of it with the board stopped.

Make yourself the sysop. Sign up through Terminal first, then run this on the machine that holds the database. It works while the board runs.

```sh
target/release/pdlnet promote yourhandle --data /path/to/pdlnet.db
```

The **Sysop** menu bans accounts, disconnects callers, blocks addresses, adds boards, closes new accounts and shows a log of what sysops did. Inside a thread, a sysop can also lock it, delete it or delete one post. `pdlnet demote` takes the rights back and `pdlnet password` sets a new password from standard input.

### Let other machines in

The board listens on `127.0.0.1` until you tell it otherwise. Give it a certificate for the name people will dial.

```sh
target/release/pdlnet serve --data /path/to/pdlnet.db \
  --tls 0.0.0.0:992 --cert fullchain.pem --key privkey.pem
```

Terminal accepts certificates from the public authorities, such as Let's Encrypt. It rejects a self-signed one, and there is no button to accept it anyway. Restart the board after you renew the certificate. Ports below 1024 need root on Linux, so use a higher port or grant the binary that one right.

Plain telnet beyond the local machine needs `--allow-plain`. Every password then crosses the network in the clear, and the login screen says so.

To run a public node:

- Give it a machine or container of its own, with nothing private on it.
- Run it as a user who owns the database and nothing else.
- Open only the TLS port in the firewall.
- Back up the database.
- Read the boards. Somebody has to be the sysop.

Do not put it behind a proxy or a tunnel that hides caller addresses. Every caller would share one address, and one address gets four connections.

## Security in plain words

### Your desktop does not trust the board

A board can draw text and color in the Terminal window. It can open a net send message box, which holds plain text and appears at most once every ten seconds. That is all it can do.

- Nothing a board sends reaches the clipboard, your files or the code that starts programs. Terminal ignores the escape sequences that ask for those.
- A board can ask Terminal a few standard questions, and Terminal answers by itself. The answers are its terminal type, its window size, the cursor position, and fixed codes that say it is working and what it supports. They never contain screen text, or anything else the board chose.
- Every buffer has a limit. Terminal reads at most 32 KB per tick, so a flood cannot freeze the desktop.
- Connecting, TLS and reading run off the desktop's thread. A dead network leaves the rest of the desktop working. A dial gives up after 30 seconds.
- TLS checks the certificate and the name. A failed check ends the call.

### The board does not trust callers

- The board stores passwords as argon2id hashes, each with its own salt. The sysop cannot read them.
- It strips control characters and escape sequences before it stores text, and again when it reads text back. One caller cannot send codes to another caller's screen.
- A bar runs down the left of every message, so a post cannot pretend to be a prompt from the board.
- All limits below apply to everybody, sysops included.

| Limit | Default |
|---|---|
| Connections | 64 total, 4 per address, 10 seconds to finish the TLS handshake |
| New connections | 20 a minute per address |
| Wrong or right passwords | 10 in ten minutes per address, 20 in fifteen minutes per account |
| New accounts | 3 an hour per address, and 20 handles tried in ten minutes |
| Boards, threads and mail opened | 120 a minute per account |
| Posts, and mail | 10 each in ten minutes per account |
| Net send | 6 a minute per account |
| Wall | 3 lines in ten minutes per account |
| Everything one account writes | 256 KB of posts and mail a day |
| The whole database | 512 MB. Callers can write until it is nine tenths full. |
| Input | 32 KB in ten seconds per connection |
| Output | 20 seconds to take what the board has queued |
| One message | 6,000 characters and 100 lines |
| Quiet caller | 3 minutes to log in, 15 minutes after that |

IPv6 callers count by their /64, because one house usually has a whole /64. Some have a /48, which holds 65,536 of those, so a /48 as a whole gets four times each address limit.

### What it does not protect

- Mail is private from other callers. The sysop holds the database and can read it.
- There is no email address on an account, so there is no reset link. The sysop sets a new password by hand.
- Somebody who knows your handle can spend its password attempts and keep you from logging in for fifteen minutes. A call that is already up stays up.
- The caps stop one rude machine. They do not stop thousands of machines at once.
- The board does not filter what people write. It gives the sysop tools to deal with it.
