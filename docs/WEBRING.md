# The PlausibleOS webring

A ring of hand-made pages that load in Janus Navigator, the browser inside PlausibleOS. Navigator runs no JavaScript and reads no style sheets. If your page worked in 1994, you're most of the way there.

In PlausibleOS, open **Main, PDL Webring**, or use the **Ring** menu in Navigator. **Previous Site**, **Next Site** and **Random Site** walk the list. The bundled pages work with the network off.

![The ring directory in Janus Navigator](screenshots/Webring.png)

## Make a page that works

Write plain HTML and serve it over HTTPS. Navigator displays HTML and plain text up to 512 KB. Ring pages have a much smaller budget, listed below.

| Tags | In Navigator | Notes |
|---|---|---|
| `title` | Works | Window title |
| `a` | Works | `href` links, http and https |
| `p` `br` | Works | Paragraphs and line breaks |
| `hr` | Works | Horizontal rule |
| `h1` `h2` `h3` `h4` `h5` `h6` | Works | Times headings |
| `b` `strong` | Works | Bold |
| `font` | Works | `size` 1 to 7. `color` and `face` are ignored |
| `code` `pre` | Works | Fixed font. `pre` keeps spaces and lines |
| `center` | Works | Centered content |
| `ul` `ol` `li` | Works | Bulleted `ul` and numbered `ol` lists |
| `dl` `dt` `dd` `blockquote` `address` `div` | Works | Block breaks, no indent |
| `table` `caption` `tr` `td` `th` | Works | `width`, `cellpadding`, `align`, `valign`. No borders or spans |
| `img` | Works | GIF, BMP and PNG at natural size, `alt` text otherwise |
| `form` `input` `textarea` | Works | GET forms: text, hidden and submit. `textarea` is one line |
| `html` `head` `body` `meta` `i` `em` `u` `tt` `small` `big` `span` | Words only | Words only. Body colors are ignored |
| `head` `style` `script` `noscript` `template` `svg` `iframe` `object` | Hidden | Skipped with their contents |
| `select` `button` `canvas` `video` `audio` | Hidden | Skipped with their contents |

Any tag missing from the table is treated as words only. The table comes from the parser in `src/browser/page.rs`, and a test fails when this copy drifts. To print it again:

```sh
cargo run --locked --example webring -- tags
```

A few things that will bite you:

* Body colors are ignored. Pages are black on white with blue links.
* Pictures show at their real size. `width` and `height` don't scale them.
* A downloaded picture can be at most 1024 pixels on a side.
* Animated GIFs show their first frame.
* Forms are GET only. There are no cookies.
* A page on the public web can't link to, submit to, redirect to or load pictures from an address on your own network, even by a name that points there.
* Navigator stops reading a page that's too complex and shows the start of it.

## Link to the ring

Every listed page links to the directory, `https://win.pdl.wtf/RING.HTM`. Add the other three links if you want visitors to keep moving. Replace `yourid` with your id from the registry.

```html
<p>PlausibleOS webring:
<a href="https://win.pdl.wtf/RING.HTM?go=prev&amp;from=yourid">previous</a>,
<a href="https://win.pdl.wtf/RING.HTM?go=next&amp;from=yourid">next</a>,
<a href="https://win.pdl.wtf/RING.HTM?go=random&amp;from=yourid">random</a>,
<a href="https://win.pdl.wtf/RING.HTM">all sites</a>.
```

Navigator reads `go` and `from` itself and jumps straight to the neighbor. Any other browser ignores them and opens the directory.

## Submit a site

1. Add an entry to `webring/sites.json`. The ring goes in file order, so add yours at the end.

   ```json
   {
     "id": "yourid",
     "title": "Your site",
     "url": "https://example.org/ring.htm",
     "owner": "Your name",
     "description": "One line about it.",
     "button": "https://example.org/button.gif"
   }
   ```

   `id` is a to z, 0 to 9 and hyphens. `button` is optional and has to be an 88 x 31 GIF.
2. Save a copy of your page as `webring/fixtures/yourid.htm`. CI checks that copy, because CI doesn't get to use the network for this.
3. Rebuild the directory and run both checks. The live one downloads your page and pictures the way Navigator would.

   ```sh
   cargo run --locked --example webring -- generate
   cargo run --locked --example webring -- check
   cargo run --locked --example webring -- check --live
   cargo test --locked
   ```

4. Open a pull request.

PlausibleOS also runs in a browser tab, where the browser blocks sites that don't allow it. To let those visitors in, have your server send `Access-Control-Allow-Origin: *` with your page and pictures. The apps don't need it, so it's optional.

## Rules for staying listed

The validator enforces these:

* HTML is at most 32 KB. Each picture is at most 64 KB. A page and its pictures are at most 128 KB, with no more than 32 pictures.
* No `script`, `noscript`, `iframe`, `frame`, `object`, `embed`, `applet`, `svg`, `canvas`, `video`, `audio`, `template`, `select` or `button` tags. No `on...` attributes and no `javascript:` links.
* The page has a `title` and shows something without JavaScript.
* Every `img` has `alt` text.
* Pictures are GIF, BMP or PNG.
* Forms use `method=get`.
* Nesting stays shallow enough that Navigator doesn't cut the page off.
* The page links to the ring directory.

A person enforces the last two. The site is yours, and it stays up. Run `check --live` now and then, because a site that fails it or goes dark can be taken off the list until it's fixed.

## Guestbook

If you want people to be able to sign your page, [webring/guestbook](../webring/guestbook/) is a small server you run yourself. It takes a GET form and renders plain HTML, so it needs no JavaScript.

![Signing the guestbook in Janus Navigator](screenshots/Guestbook.png)

## Publishing the directory

Navigator ships with a copy of `RING.HTM`. When it can reach `https://win.pdl.wtf/RING.HTM`, it takes the newer member list from there and keeps it beside your settings. The file to publish is `assets/browser/RING.HTM`. Publishing it is a manual step.
