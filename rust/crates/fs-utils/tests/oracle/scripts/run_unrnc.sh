set -u
mkdir -p /out/unpacked
: > /out/rnc_hashes_all.txt
: > /out/rnc_fail.txt
for f in /synd-data/*; do
  n=$(basename "$f")
  hdr=$(head -c 4 "$f" | od -An -tx1 | tr -d ' \n')
  if [ "$hdr" = "524e4301" ]; then
    if ./unrnc "$f" "/out/unpacked/$n" 2>/out/err.txt; then
      sz=$(stat -c %s "/out/unpacked/$n")
      h=$(sha256sum "/out/unpacked/$n" | cut -d' ' -f1)
      echo "$n RNC $sz $h" >> /out/rnc_hashes_all.txt
    else
      echo "$n FAIL $(tr -d '\n' < /out/err.txt)" >> /out/rnc_fail.txt
    fi
  else
    sz=$(stat -c %s "$f")
    h=$(sha256sum "$f" | cut -d' ' -f1)
    echo "$n RAW $sz $h" >> /out/rnc_hashes_all.txt
  fi
done
rm -rf /out/unpacked
wc -l /out/rnc_hashes_all.txt /out/rnc_fail.txt
grep -c " RNC " /out/rnc_hashes_all.txt
