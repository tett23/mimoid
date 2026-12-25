#!/bin/sh
# Makes the modules of time 1.12.2 and Data.Fixed of base 4.20 in the Haskell base library from the
# sources of the packages and scripts/time.patch (ADR 0202).
#
# usage: scripts/import-time.sh [--check | --update-patch] [CACHE_DIR]
#
#   (none)          write the files
#   --check         compare the files with what the patch gives, without writing them
#   --update-patch  write scripts/time.patch from the files
#
# CACHE_DIR has the two archives, or gets them from Hackage. After a change, make the syntax trees
# again with `cargo run --example gen_base_trees` in languages/haskell.
set -eu

time=time-1.12.2
time_sha256=dba0b047a230e823ce08007b4a6c2cd0a1e9e899c148b72019511c0b71ebaf1e
base=base-4.20.2.0
base_sha256=4940ec8314a295673248f8f6d9e007235a041773c748eeb25916522b095182bb

mode=write
case "${1:-}" in
  --check) mode=check; shift ;;
  --update-patch) mode=update; shift ;;
  -*) sed -n '2,13p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2 ;;
esac

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
lib=$root/languages/haskell/lib
patch=$root/scripts/time.patch
files="Data/Fixed.hs
  Data/Format.hs Data/Time.hs Data/Time/Calendar.hs Data/Time/Calendar/CalendarDiffDays.hs
  Data/Time/Calendar/Days.hs Data/Time/Calendar/Easter.hs Data/Time/Calendar/Gregorian.hs
  Data/Time/Calendar/Julian.hs Data/Time/Calendar/JulianYearDay.hs Data/Time/Calendar/Month.hs
  Data/Time/Calendar/MonthDay.hs Data/Time/Calendar/OrdinalDate.hs Data/Time/Calendar/Private.hs
  Data/Time/Calendar/Quarter.hs Data/Time/Calendar/Types.hs Data/Time/Calendar/Week.hs
  Data/Time/Calendar/WeekDate.hs Data/Time/Clock.hs Data/Time/Clock/Internal/AbsoluteTime.hs
  Data/Time/Clock/Internal/DiffTime.hs Data/Time/Clock/Internal/NominalDiffTime.hs
  Data/Time/Clock/Internal/POSIXTime.hs Data/Time/Clock/Internal/SystemTime.hs
  Data/Time/Clock/Internal/UniversalTime.hs Data/Time/Clock/Internal/UTCDiff.hs
  Data/Time/Clock/Internal/UTCTime.hs Data/Time/Clock/POSIX.hs Data/Time/Clock/System.hs
  Data/Time/Clock/TAI.hs Data/Time/Format.hs Data/Time/Format/Format/Class.hs
  Data/Time/Format/Format/Instances.hs Data/Time/Format/Internal.hs Data/Time/Format/ISO8601.hs
  Data/Time/Format/Locale.hs Data/Time/Format/Parse.hs Data/Time/Format/Parse/Class.hs
  Data/Time/Format/Parse/Instances.hs Data/Time/LocalTime.hs
  Data/Time/LocalTime/Internal/CalendarDiffTime.hs Data/Time/LocalTime/Internal/LocalTime.hs
  Data/Time/LocalTime/Internal/TimeOfDay.hs Data/Time/LocalTime/Internal/TimeZone.hs
  Data/Time/LocalTime/Internal/ZonedTime.hs"

work=$(mktemp -d "${TMPDIR:-/tmp}/import-time.XXXXXX")
trap 'rm -rf "$work"' EXIT

cache=${1:-$work}

# fetch NAME SHA256: unpacks a package.
fetch() {
  archive=$cache/$1.tar.gz
  [ -f "$archive" ] || curl -sSfL -o "$archive" "https://hackage.haskell.org/package/$1/$1.tar.gz"
  if command -v sha256sum >/dev/null 2>&1; then
    actual=$(sha256sum "$archive" | cut -d' ' -f1)
  else
    actual=$(shasum -a 256 "$archive" | cut -d' ' -f1)
  fi
  if [ "$actual" != "$2" ]; then
    echo "error: $archive has SHA-256 $actual, not $2" >&2
    exit 1
  fi
  tar -xzf "$archive" -C "$work"
}
fetch "$time" "$time_sha256"
fetch "$base" "$base_sha256"

# Prints the module that the preprocessor makes from the file $1, as a compiler other than GHC
# sees it. It leaves out the comments except the copyright, and the blank lines next to them.
convert() {
  case $1 in
    Data/Fixed.hs) package=$base directory=src ;;
    *) package=$time directory=lib ;;
  esac
  source=$work/$package/$directory/$1
  cat <<END
-- Made from $directory/$1 of $package by
-- scripts/import-time.sh and scripts/time.patch (ADR 0202). Do not edit.
--
END
  sed -n '/^-- Copyright/p' "$source"
  { echo '#undef __GLASGOW_HASKELL__'; cat "$source"; } >"$work/source.hs"
  cargo run --quiet --locked --manifest-path "$root/languages/haskell/Cargo.toml" \
    --example cpp_with_defines -- "$work/source.hs" >"$work/preprocessed"
  awk '
    /^[ \t]*\{-/ && !/\{-#/ { block = 1 }
    block { if (/-\}/) block = 0; next }
    /^[ \t]*--+([^!#$%&*+.\/<=>?@\\^|~:-]|$)/ || /^[ \t]*-- *\|/ { next }
    /^\{-# LANGUAGE CPP #-\}/ { next }
    { sub(/[ \t]+--( .*)?$/, ""); sub(/[ \t]+$/, "") }
    /^$/ { blank = 1; next }
    { if (blank) print ""; blank = 0; print }
  ' "$work/preprocessed"
}

for f in $files; do
  mkdir -p "$(dirname -- "$work/a/$f")"
  convert "$f" >"$work/a/$f"
done

if [ "$mode" = update ]; then
  mkdir "$work/b"
  : >"$work/new.patch"
  for f in $files; do
    mkdir -p "$(dirname -- "$work/b/$f")"
    cp "$lib/$f" "$work/b/$f"
    # diff exits with 1 when the files differ. The labels leave out the time stamps.
    (cd "$work" && diff -U1 --label "a/$f" --label "b/$f" "a/$f" "b/$f") >>"$work/new.patch" ||
      [ "$?" -eq 1 ]
  done
  cp "$work/new.patch" "$patch"
  exit 0
fi

(cd "$work/a" && patch -s -p1 <"$patch")
status=0
for f in $files; do
  if [ "$mode" = check ]; then
    diff -u "$lib/$f" "$work/a/$f" || status=1
  else
    mkdir -p "$(dirname -- "$lib/$f")"
    cp "$work/a/$f" "$lib/$f"
  fi
done
exit "$status"
