set -e
cd /out
g++ -std=c++20 -O2 -I /fs/utils/include src/oracle_cfg.cpp /fs/utils/src/configfile.cpp -o oracle_cfg
for f in cfg_cases/*.in; do
  b=${f%.in}
  if [ -f "$b.args" ]; then
    d=$(cut -f1 "$b.args"); c=$(cut -f2 "$b.args"); s=$(cut -f3 "$b.args")
    ./oracle_cfg dump "$f" "$d" "$c" "$s" > "$b.out"
  else
    ./oracle_cfg dump "$f" > "$b.out"
  fi
done
ls cfg_cases/*.out | wc -l
