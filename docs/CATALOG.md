# Catalog

Shareware is the program catalog inside PlausibleOS. Open it from the Main group, or choose File, Run and type `SHAREWARE`. Pick a program, choose Install, read what it asks for and answer. It lands in the Applications group.

| Browse | Answer before it installs |
|:---:|:---:|
| ![Shareware listing the two sample apps](screenshots/Shareware.png) | ![Shareware asking before it installs Pixels](screenshots/SharewareAsk.png) |

The listing is [catalog/index.json](../catalog/index.json) in this repository, with the packages beside it in [catalog/packages](../catalog/packages). A running PlausibleOS reads the copy on the `master` branch. It also carries a copy from the day it was built, so you can browse and install the two sample apps with the network off.

Update appears when the listing has a newer version than yours. It takes the Update button or the Program menu, and Shareware asks every time, naming the publisher, the id, what the app may do and which file types it opens. Enter and double-click only open what you have. Remove deletes the installed package and leaves the files you saved with it.

An id stays with its publisher. If the app you have under an id is by someone else, Shareware will not update over it.

## Submit an app by pull request

1. Build and pack your app as [Apps](APPS.md) describes. The catalog requires `author` and `description` in the manifest. Keep the description to one line.
2. Copy the package to `catalog/packages/<id>-<version>.pos`, such as `com.example.clicks-1.0.0.pos`.
3. Print its index entry.

   ```sh
   cargo run --example catalog_entry -- catalog/packages/com.example.clicks-1.0.0.pos
   ```

4. Paste the entry into the `apps` list in `catalog/index.json`. The list is sorted by id. For a new app, also add its id and your author name to `publishers`, exactly as the manifest spells it.
5. Run the validator.

   ```sh
   cargo test --test catalog
   ```

6. Open a pull request that changes only `catalog/`. In the description, link your source, give the command that builds your module and say why you need each capability.

To publish a new version, raise the version in your manifest, add the new package, delete the old one and replace the entry. Never put different bytes under a version that is already listed. The two sample packages are also built into PlausibleOS, so changing one means updating its file name in [src/shareware.rs](../src/shareware.rs).

## What the validator checks

It runs as part of `cargo test`, so a pull request that fails it cannot pass CI.

- Every entry has exactly the eleven fields, within their length limits.
- Every id appears in `publishers`, and the entry's author matches the name there.
- Ids are listed once, in order. No two apps share a name, ignoring case, spaces and punctuation. Names and authors cannot hold invisible characters.
- Every entry's package is a regular file in `catalog/packages`, and every file there has an entry.
- The URL points at that file on this repository's `master` branch.
- The size and SHA-256 match the file.
- The package passes the same validation the installer runs. That includes refusing an app named like a built-in program or PlausibleOS.
- Name, version, author, description, capabilities, file types and icon match the package.

## What a person checks

The validator cannot read your intentions, and a compiled module is hard to read. Before merging, a reviewer checks these.

- The pull request changes only `catalog/`, apart from a sample app's file name.
- No line in `publishers` was changed or deleted. A new line belongs to a new id.
- The source link works and the build command produces the module.
- The app does what its name and description say.
- Each capability has a reason a user would accept.

## What gets an app removed

- It does something other than what it says, or hides what it does.
- It tries to trick someone into typing a password, a key or payment details.
- It contains someone else's work without permission.
- It poses as another person, company or program.
- It crashes or stops working and nobody fixes it.
- Its source disappears.
- Its author asks.

Removing an app deletes its entry and package from `catalog/`. Its line in `publishers` stays, so nobody else can publish under that id. Running copies of PlausibleOS drop it the next time they read the listing. Copies already installed stay on their owners' computers, and Git history keeps the old file.

## How a download is checked

These checks are the same in the Mac, Linux, Windows and [browser](HOSTS.md#what-works-where) builds.

Shareware downloads over HTTPS only, does not follow redirects and stops at the size in the listing. It then compares the size and SHA-256, validates the package and confirms that the manifest matches the listing. For a new app it then asks the same question every other install asks. For an update it asked before the download. Only a yes reaches the installer. A failure writes nothing, and neither does an app claiming a file type that another installed app holds.
