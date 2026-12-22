#!/usr/bin/env bash
# The version the commit checked out releases as (.github/workflows/release.yml),
# SemVer from the last tag v<major>.<minor>.<patch> it descends from and the
# commits since:
#
#   +semver: major   (or breaking)  the major goes up
#   +semver: minor   (or feature)   the minor goes up
#   +semver: none    (or skip)      the commit asks for no release
#
# anywhere in a commit's message. The strongest of the commits wins; a commit
# saying none of them asks for a patch; a merge commit counts only for what
# it says. With no tag yet, the first release is 0.1.0. Prints the version,
# or nothing when there is none to release.
#
# The project stays in 0.x: from a 0.x tag, a commit asking for the major is
# an error. Leaving 0.x is an edit of this script.
#
#   version.sh [<commit>]
set -euo pipefail
head=${1:-HEAD}

last=$(git describe --tags --abbrev=0 --match 'v[0-9]*.[0-9]*.[0-9]*' "$head" 2>/dev/null || true)
if [ -z "$last" ]; then
  echo 0.1.0
  exit 0
fi

# 0 none, 1 patch, 2 minor, 3 major.
level() {
  local message=$1 merge=$2
  if grep -Eiq '\+semver:[[:space:]]*(major|breaking)\b' <<< "$message"; then echo 3
  elif grep -Eiq '\+semver:[[:space:]]*(minor|feature)\b' <<< "$message"; then echo 2
  elif grep -Eiq '\+semver:[[:space:]]*(patch|fix)\b' <<< "$message"; then echo 1
  elif grep -Eiq '\+semver:[[:space:]]*(none|skip)\b' <<< "$message"; then echo 0
  elif [ "$merge" = 1 ]; then echo 0
  else echo 1
  fi
}

IFS=. read -r major minor patch <<< "${last#v}"
bump=0
while read -r commit parents; do
  merge=0
  [ "$(wc -w <<< "$parents")" -gt 1 ] && merge=1
  l=$(level "$(git log -1 --format=%B "$commit")" "$merge")
  if [ "$l" = 3 ] && [ "$major" = 0 ]; then
    echo "version.sh: commit $commit asks for a major, and the project stays in 0.x (last tag $last)" >&2
    exit 1
  fi
  [ "$l" -gt "$bump" ] && bump=$l
done < <(git log --format='%H %P' "$last..$head")

case $bump in
  3) echo "$((major + 1)).0.0" ;;
  2) echo "$major.$((minor + 1)).0" ;;
  1) echo "$major.$minor.$((patch + 1))" ;;
  0) ;;
esac
