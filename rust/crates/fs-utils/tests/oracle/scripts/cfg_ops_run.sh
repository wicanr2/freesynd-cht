set -e
cd /out
g++ -std=c++20 -O2 -I /fs/utils/include src/oracle_cfg.cpp /fs/utils/src/configfile.cpp -o oracle_cfg
for f in cfg_ops/*.ops; do
  b=${f%.ops}
  if [ -f "$b.in" ]; then ./oracle_cfg ops "$b.in" "$f" > "$b.out"; else ./oracle_cfg ops - "$f" > "$b.out"; fi
done
ls cfg_ops/*.out | wc -l
