set -u
cd /out
g++ -std=c++20 -O1 -g -fsanitize=address,undefined -fno-sanitize-recover=all -I /fs/utils/include src/oracle_rnc.cpp /fs/utils/src/dernc.cpp -o oracle_rnc
D=rnc-dump
: > $D/cpp.txt
for f in $D/*.bin; do
  n=$(basename "$f" .bin)
  r=$(ASAN_OPTIONS=detect_leaks=0 timeout 20 ./oracle_rnc "$f" 2>/dev/null)
  rc=$?
  if [ $rc -ne 0 ]; then r="ub"; fi
  printf '%s\t%s\n' "$n" "$r" >> $D/cpp.txt
done
wc -l $D/cpp.txt
