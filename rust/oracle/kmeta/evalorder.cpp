// SPDX-License-Identifier: GPL-3.0-or-later
#include <cstdio>
#include <cstdlib>
#include <string>
static const char* const names[] = {"A","B","C","D","E","F","G","H",0};
struct Agent { std::string n; bool m; Agent(const char* a, bool b): n(a), m(b) {} };
int main() {
    srand(1);
    int onlyWomen = 0;
    Agent* a = new Agent(names[rand() % 8], onlyWomen ? true : ((rand() % 2) == 0));
    srand(1);
    int r1 = rand(); int r2 = rand();
    printf("r1=%d r2=%d name=%s male=%d\n", r1, r2, a->n.c_str(), a->m);
    printf("name_from_r1=%s male_from_r2=%d | name_from_r2=%s male_from_r1=%d\n", names[r1 % 8], (r2 % 2)==0, names[r2%8], (r1%2)==0);
    return 0;
}
