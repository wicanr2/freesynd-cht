set -e
cd /out
for f in pf_cases/*.script; do
  ./oracle_pf read pf_ref.bin "$f" > "${f%.script}.out"
done
./oracle_pf write2 pf_w2.bin > pf_w2.out
sha256sum pf_w2.bin
od -An -tx1 -v pf_w2.bin
cat pf_w2.out
