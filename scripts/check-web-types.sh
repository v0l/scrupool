#!/usr/bin/env bash
set -euo pipefail

dir="${1:-web/dist}"
known="html js mjs css xml txt svg png jpg jpeg webp gif ico woff woff2 json map webmanifest"

if [ ! -f "$dir/index.html" ]; then
    echo "no $dir/index.html, run bun run build in web/" >&2
    exit 1
fi

status=0
while IFS= read -r -d '' file; do
    name="${file##*/}"
    ext="${name##*.}"
    ext="${ext,,}"
    if [ "$ext" = "$name" ] || [[ " $known " != *" $ext "* ]]; then
        echo "no content type for ${file#"$dir"/}" >&2
        status=1
    fi
done < <(find "$dir" -type f ! -name '.*' -print0)
exit $status
