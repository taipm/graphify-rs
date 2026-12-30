#!/usr/bin/env bash
set -euo pipefail

root="${1:-$(cd "$(dirname "$0")/.." && pwd)}"
cd "$root"

if [ -z "$(find crates -name '*.rs' -type f)" ]; then
    echo "invariants: no Rust sources under $root/crates" >&2
    exit 1
fi

status=0

find crates -name '*.rs' -type f -exec awk '
    FNR == 500 { print FILENAME ": 500 lines or more"; bad = 1 }
    END { exit bad }
' {} + || status=1

# A #[cfg(test)] module ends at the closing brace on its own indentation, as rustfmt lays it out.
# shellcheck disable=SC2016
find crates -name '*.rs' -type f ! -path 'crates/*/tests/*' -exec awk '
    FNR == 1 { pending = 0; skipping = 0 }
    skipping { if ($0 == close_line) skipping = 0; next }
    /^[ \t]*#\[cfg\(test\)\][ \t]*$/ { pending = 1; next }
    pending && /^[ \t]*(pub(\([a-z]+\))? )?mod [A-Za-z0-9_]+ \{[ \t]*$/ {
        match($0, /^[ \t]*/)
        close_line = substr($0, 1, RLENGTH) "}"
        skipping = 1
        pending = 0
        next
    }
    !/^[ \t]*#\[/ { pending = 0 }
    {
        line = " " $0 " "
        sub(/[ \t]\/\/.*/, " ", line)
        gsub(/"([^"\\]|\\.)*"/, "\"\"", line)
        if (line ~ /[^A-Za-z0-9_]unsafe[^A-Za-z0-9_]/ ||
            line ~ /\.unwrap\(\)/ ||
            line ~ /[^A-Za-z0-9_]expect\(/ ||
            line ~ /[^A-Za-z0-9_](panic|todo)!/ ||
            line ~ /#!?\[.*allow\(/) {
            print FILENAME ":" FNR ": " $0
            bad = 1
        }
    }
    END { exit bad }
' {} + || status=1

# tree-sitter-blood is the grammar FFI crate. Its LANGUAGE binding must call
# LanguageFn::from_raw, which is unsafe; that one file is the allowlisted exception.
ffi="tree-sitter-blood/src/lib.rs"
if [ -f "$ffi" ]; then
    awk '
        {
            line = " " $0 " "
            sub(/[ \t]\/\/.*/, " ", line)
            gsub(/"([^"\\]|\\.)*"/, "\"\"", line)
            if (line ~ /\.unwrap\(\)/ ||
                line ~ /[^A-Za-z0-9_]expect\(/ ||
                line ~ /[^A-Za-z0-9_](panic|todo)!/ ||
                line ~ /#!?\[.*allow\(/) {
                print FILENAME ":" FNR ": " $0
                bad = 1
            }
            if (line ~ /[^A-Za-z0-9_]unsafe[^A-Za-z0-9_]/ &&
                $0 !~ /unsafe extern "C"/ &&
                $0 !~ /unsafe \{ LanguageFn::from_raw/) {
                print FILENAME ":" FNR ": " $0
                bad = 1
            }
        }
        END { exit bad }
    ' "$ffi" || status=1
fi

if [ "$status" -ne 0 ]; then
    echo "invariants: failed" >&2
    exit 1
fi
echo "invariants: ok"
