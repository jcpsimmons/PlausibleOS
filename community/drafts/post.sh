#!/bin/bash
# Create the labels, seed issues and welcome post with the gh CLI.
#
#   community/drafts/post.sh                     print the plan, change nothing
#   community/drafts/post.sh --apply             create labels and issues
#   community/drafts/post.sh --apply --welcome   also post the welcome discussion
#
# Set REPO to use a different repository. The dry run never calls gh.
# Issues for bounties that have closed are skipped. With --apply, so are
# issues whose exact title already exists, so it is safe to run again.
set -euo pipefail
cd "$(dirname "$0")"
repo=${REPO:-jcpsimmons/PlausibleOS}
apply=0
welcome=0
for arg in "$@"; do
  case $arg in
    --apply) apply=1 ;;
    --welcome) welcome=1 ;;
    *) echo "Unknown option $arg" >&2; exit 2 ;;
  esac
done

run() {
  if ((apply)); then
    "$@"
  else
    printf '  '
    printf '%q ' "$@"
    printf '\n'
  fi
}
field() { sed -n "s/^$1: //p" "$2" | head -1; }
body() { sed '1,/^$/d' "$1"; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
((apply)) || echo "Dry run for $repo. Nothing will be created. Add --apply to do it."

echo 'Labels'
while IFS=$'\t' read -r name color description; do
  run gh label create "$name" -R "$repo" --color "$color" --description "$description" --force
done < <(tail -n +2 labels.tsv)

echo 'Issues'
open=$(python3 -c 'import json; print(*[b["id"] for b in json.load(open("../../docs/bounties.json"))["bounties"]])')
titles=
((apply)) && titles=$(gh issue list -R "$repo" --state all --limit 1000 --json title --jq '.[].title')
for file in issues/B*.md; do
  id=$(basename "$file" .md)
  title=$(field title "$file")
  if [[ " $open " != *" $id "* ]]; then
    echo "  skip $id, no longer open"
    continue
  fi
  if grep -Fxq -- "$title" <<<"$titles"; then
    echo "  skip $id, already posted"
    continue
  fi
  { body "$file"
    printf '\nThis is bounty %s on the [board](https://github.com/%s/blob/master/docs/BOUNTIES.md#%s). ' \
      "$id" "$repo" "$(tr '[:upper:]' '[:lower:]' <<<"$id")"
    printf 'Leave a comment here if you want it. [CONTRIBUTING.md](https://github.com/%s/blob/master/CONTRIBUTING.md) covers the build and the tests.\n' "$repo"
  } > "$work/$id.md"
  args=()
  IFS=, read -ra labels <<<"$(field labels "$file")"
  for label in "${labels[@]}"; do args+=(--label "${label# }"); done
  run gh issue create -R "$repo" --title "$title" --body-file "$work/$id.md" "${args[@]}"
done

if ((welcome)); then
  echo 'Welcome post'
  title=$(field title discussions/welcome.md)
  category=$(field category discussions/welcome.md)
  body discussions/welcome.md > "$work/welcome.md"
  if ((apply)); then
    # Discussions have no gh subcommand, so this goes through GraphQL.
    ids=$(gh api graphql -f owner="${repo%/*}" -f name="${repo#*/}" -f query='
      query($owner: String!, $name: String!) {
        repository(owner: $owner, name: $name) {
          id
          discussionCategories(first: 25) { nodes { id name } }
        }
      }' --jq ".data.repository | .id, (.discussionCategories.nodes[] | select(.name == \"$category\") | .id)")
    { read -r repository; read -r category_id || true; } <<<"$ids"
    [[ -n ${category_id:-} ]] || { echo "Turn on Discussions and add the $category category first." >&2; exit 1; }
    gh api graphql -f repo="$repository" -f category="$category_id" -f title="$title" \
      -F body=@"$work/welcome.md" -f query='
      mutation($repo: ID!, $category: ID!, $title: String!, $body: String!) {
        createDiscussion(input: {repositoryId: $repo, categoryId: $category, title: $title, body: $body}) {
          discussion { url }
        }
      }' --jq .data.createDiscussion.discussion.url
  else
    echo "  post \"$title\" in $category"
  fi
fi
((apply)) || echo 'Dry run finished. Nothing was created.'
