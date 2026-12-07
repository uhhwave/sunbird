#!/bin/sh
# Assembles what GitHub Pages serves at assets.sunbird.tools. A Pages deploy
# replaces the whole site, so each one carries both update channels: the one
# just built, and the other as the live site serves it.
#
#   sh scripts/assemble-site.sh <stable|prerelease> <built> <dist>
#
# <built> holds the channel's pkg/, plugins/ and version.json. Stable goes at
# the root and prerelease under prerelease/, each beside the site.tar.gz that
# sunbird-tools/site builds from. LIVE overrides the live site (a local server
# for testing), and NONCE keys the fetch past the CDN's cache.
#
# The other channel must come along, or the deploy fails: stable always, and
# prerelease once channels.txt says the site has it, so deploys from main
# work before the first prerelease one.
set -eu

channel=${1:-} built=${2:-} dist=${3:-}
live=${LIVE:-https://assets.sunbird.tools}
nonce=${NONCE:-$(date +%s)}
case $channel in
   stable) here=$dist there=$dist/prerelease other=prerelease from=$live/prerelease ;;
   prerelease) here=$dist/prerelease there=$dist other=stable from=$live ;;
   *)
      echo "usage: $0 <stable|prerelease> <built> <dist>" >&2
      exit 1
      ;;
esac
for part in pkg plugins version.json; do
   [ -e "$built/$part" ] || { echo "$built has no $part" >&2; exit 1; }
done

# Prints the HTTP status, with the body in $2. curl fails on no answer at all.
get() { curl -sS -L --retry 3 -H 'Cache-Control: no-cache' -o "$2" -w '%{http_code}' "$1?nonce=$nonce"; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
status=$(get "$from/site.tar.gz" "$work/site.tar.gz")
case $status in
   200) ;;
   404)
      if [ "$other" = stable ]; then
         echo "$from/site.tar.gz is missing, so stable would be lost" >&2
         exit 1
      fi
      listed=$(get "$live/channels.txt" "$work/channels.txt")
      if [ "$listed" = 200 ] && grep -qx prerelease "$work/channels.txt"; then
         echo "$from/site.tar.gz is missing, but channels.txt lists prerelease" >&2
         exit 1
      fi
      echo "The site has no prerelease channel yet, deploying stable alone."
      other=
      ;;
   *)
      echo "$from/site.tar.gz answered HTTP $status" >&2
      exit 1
      ;;
esac

rm -rf "$dist"
mkdir -p "$here"
touch "$dist/.nojekyll"
cp -R "$built/pkg" "$built/plugins" "$built/version.json" "$here/"
tar czf "$here/site.tar.gz" -C "$built" pkg plugins version.json
if [ -n "$other" ]; then
   mkdir -p "$there"
   # Named members only, so a stray path in the archive goes nowhere.
   tar xzf "$work/site.tar.gz" -C "$there" pkg plugins version.json
   grep -q '"loader"' "$there/version.json" || {
      echo "$from/site.tar.gz has no loader in its version.json" >&2
      exit 1
   }
   cp "$work/site.tar.gz" "$there/site.tar.gz"
fi
{
   echo stable
   if [ "$channel" = prerelease ] || [ -n "$other" ]; then echo prerelease; fi
} >"$dist/channels.txt"
echo "Assembled $channel${other:+ with $other from $from} in $dist"
