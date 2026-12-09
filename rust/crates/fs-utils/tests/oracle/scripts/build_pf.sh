set -e
cd /out
g++ -std=c++20 -O2 -I /fs/utils/include src/oracle_pf.cpp /fs/utils/src/portablefile.cpp -o oracle_pf
./oracle_pf write pf_ref.bin
ls -l pf_ref.bin
sha256sum pf_ref.bin
