set -e
cd /out
g++ -std=c++20 -O2 -DFS_ETC_DIR='"/x"' -DFS_DATA_DIR='"/x"' -I /out/shim -I /fs/utils/include \
  src/oracle_file.cpp /fs/utils/src/file.cpp /fs/utils/src/log.cpp /fs/utils/src/configfile.cpp \
  /fs/utils/src/portablefile.cpp /fs/utils/src/dernc.cpp /fs/utils/src/seqmodel.cpp -lz -o oracle_file
rm -rf /out/unpacked
./oracle_file > oracle_file.stdout
grep -c '^FILE ' oracle_file.stdout
grep -v '^FILE ' oracle_file.stdout | head -40
