set -e
cd /out
: > config_oracle_sha256.txt
for rel in ref/research.dat ref/weapons.dat lang/chinese-tw.lng lang/english.lng lang/french.lng lang/german.lng lang/italian.lng; do
  sha=$(./oracle_cfg dump /assets/$rel | sha256sum | cut -d' ' -f1)
  echo "$rel $sha" >> config_oracle_sha256.txt
done
cat config_oracle_sha256.txt
./oracle_cfg dump /assets/ref/weapons.dat | head -3
./oracle_cfg dump /assets/lang/chinese-tw.lng | head -3
