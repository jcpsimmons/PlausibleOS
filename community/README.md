# Community files

* `board/` holds the inputs for the [bounty board](../docs/BOUNTIES.md). `bounties.json` is written by hand. `files.tsv` and `menus.tsv` are an index of the original archive, made by `python3 scripts/bounties.py --import WIN31.7z`.
* `drafts/` holds text for GitHub labels, issues and discussions. `drafts/post.sh` prints what it would create. It creates nothing unless you add `--apply`.
