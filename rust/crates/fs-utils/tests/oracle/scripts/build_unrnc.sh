set -e
cd /out
g++ -std=c++20 -O2 -I /fs/utils/include /fs/../cht-tools/unrnc.cpp /fs/utils/src/dernc.cpp -o unrnc
