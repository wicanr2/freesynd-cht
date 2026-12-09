set -e
cd /out
: > rnc_oracle_sha256.txt
while read tag name kind size; do
  [ "$tag" = FILE ] || continue
  raw=$(sha256sum "/synd-data/$name" | cut -d' ' -f1)
  sha=$(sha256sum "/out/unpacked/$name" | cut -d' ' -f1)
  echo "$name $kind $raw $size $sha" >> rnc_oracle_sha256.txt
done < oracle_file.stdout
wc -l rnc_oracle_sha256.txt
# 與 unrnc（tools/unrnc.cpp，直接用 dernc.cpp）的結果交叉比對：名稱、種類、長度、解壓後 SHA-256
awk '{print $1, $2, $4, $5}' rnc_oracle_sha256.txt | sort > a.txt
awk '{print $1, $2, $3, $4}' rnc_hashes_all.txt | sort > b.txt
if diff -q a.txt b.txt >/dev/null; then echo "與 unrnc 結果完全一致"; else echo "與 unrnc 結果不同"; diff a.txt b.txt | head; fi
grep -c ' RNC ' rnc_oracle_sha256.txt
grep -c ' RAW ' rnc_oracle_sha256.txt
rm -rf /out/unpacked
