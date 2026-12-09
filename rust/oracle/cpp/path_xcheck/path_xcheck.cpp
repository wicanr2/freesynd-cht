// 尋路對拍：讀 Rust 測試產生的 scenarios.txt，用 C++ 參考版跑同樣的情境，輸出格式與 Rust 相同。
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <iostream>
#include <list>
#include <memory>
#include <string>
#include <vector>
#include <map>
#include <set>
#include <sstream>
#include <functional>
#include <algorithm>

#define private public
#define protected public
#include "fs-engine/gfx/tilemanager.h"
#include "fs-kernel/model/map.h"
#include "fs-kernel/model/mission.h"
#include "fs-kernel/model/ped.h"
#include "fs-kernel/model/pathsurfaces.h"
#include "fs-kernel/model/path.h"
#undef private
#undef protected

using namespace fs_knl;

static std::string pos(const TilePoint &p) {
    char b[128];
    snprintf(b, sizeof b, "%d %d %d %d %d %d", p.tx, p.ty, p.tz, p.ox, p.oy, p.oz);
    return b;
}

int main(int argc, char **argv) {
    if (argc < 2) { fprintf(stderr, "usage: path_xcheck scenarios.txt\n"); return 2; }
    std::ifstream in(argv[1]);
    fs_eng::TileManager tm;
    Mission *m = nullptr;
    Map *map = nullptr;
    int map_no = 0;
    std::string tag;
    while (in >> tag) {
        if (tag == "MAP") {
            int mx, my, mz;
            in >> mx >> my >> mz;
            map = new Map(&tm, 1);
            map->max_x_ = mx; map->max_y_ = my; map->max_z_ = mz;
            LevelData::MapInfos infos;
            memset(&infos, 0, sizeof infos);
            m = new Mission(infos, NULL);
            m->p_map_ = map;
            m->mmax_x_ = mx; m->mmax_y_ = my; m->mmax_z_ = mz;
            m->mmax_m_xy = mx * my;
            int n = mx * my * mz;
            m->mtsurfaces_ = new uint8_t[n];
            m->mdpoints_ = new floodPointDesc[n];
            m->mdpoints_cp_ = new floodPointDesc[n];
            memset(m->mdpoints_, 0, n * sizeof(floodPointDesc));
            printf("map %d\n", map_no++);
        } else if (tag == "SURF") {
            int n; in >> n;
            for (int i = 0; i < n; i++) { int v; in >> v; m->mtsurfaces_[i] = v; }
        } else if (tag == "PTS") {
            int n; in >> n;
            for (int i = 0; i < n; i++) {
                int bf, h, md, l; in >> bf >> h >> md >> l;
                m->mdpoints_[i].bfNodeDesc = bf; m->mdpoints_[i].dirh = h;
                m->mdpoints_[i].dirm = md; m->mdpoints_[i].dirl = l; m->mdpoints_[i].lvl = 0;
            }
        } else if (tag == "PATH") {
            int s[6], g[6], max_speed, dir, follow, dtp;
            for (int &v : s) in >> v;
            in >> max_speed >> dir >> follow >> dtp;
            for (int &v : g) in >> v;
            std::vector<uint32_t> ticks(400);
            for (auto &t : ticks) in >> t;
            PedInstance *p = new PedInstance(0, map, PedInstance::kPedTypeCivilian, false, max_speed);
            p->setStartHealth(10, true);
            p->setPosition(s[0], s[1], s[2], s[3], s[4], s[5]);
            p->setDirection(dir);
            if (follow) p->state_ = PedInstance::pa_smFollowing;
            p->dist_to_pos_ = dtp;
            TilePoint goal(g[0], g[1], g[2], g[3], g[4], g[5]);
            bool ok = p->initMovementToDestination(m, goal);
            std::string path;
            for (auto it = p->dest_path_.begin(); it != p->dest_path_.end(); ++it) {
                if (it != p->dest_path_.begin()) path += ", ";
                path += pos(*it);
            }
            printf("P %d %d %zu | %s\n", ok ? 1 : 0, p->speed(), p->dest_path_.size(), path.c_str());
            for (size_t k = 0; k < ticks.size(); k++) {
                if (p->dest_path_.empty()) break;
                bool ret = p->doMove(ticks[k], m);
                printf("T %zu %d %s %d %d %zu\n", k, ret ? 1 : 0, pos(p->position()).c_str(), p->direction(), p->speed(), p->dest_path_.size());
            }
        } else if (tag == "DIR") {
            int s[6], speed, dtp, dir, ncalls;
            unsigned seed;
            DirMoveType dm;
            int b, sw, ont;
            for (int &v : s) in >> v;
            in >> speed >> dtp >> seed >> dir;
            in >> dm.dir_orig >> dm.dir_last >> dm.dir_closest >> dm.dir_closer >> dm.dir_modifier >> dm.modifier_value >> b >> sw >> ont;
            dm.bounce = b; dm.safe_walk = sw; dm.on_new_tile = ont;
            in >> ncalls;
            PedInstance *p = new PedInstance(0, map, PedInstance::kPedTypeCivilian, false, speed);
            p->setStartHealth(10, true);
            p->setPosition(s[0], s[1], s[2], s[3], s[4], s[5]);
            p->speed_ = speed;
            p->dist_to_pos_ = dtp;
            p->setDirection(dir);
            srand(seed);
            for (int k = 0; k < ncalls; k++) {
                int cdir, tx, ty, mode, dist, set_dist;
                uint32_t elapsed;
                in >> cdir >> tx >> ty >> elapsed >> mode >> dist >> set_dist;
                uint8_t mask = p->moveToDir(m, elapsed, dm, cdir, tx, ty, mode == 0 ? NULL : &dist, set_dist != 0);
                printf("M %d %d %s %d | %d %d %d %d %d %d %d | %d\n", k, mask, pos(p->position()).c_str(), p->direction(),
                    dm.dir_orig, dm.dir_last, dm.dir_closest, dm.dir_closer, dm.dir_modifier, dm.modifier_value, dm.on_new_tile ? 1 : 0, dist);
            }
            printf("R %d\n", rand());
        } else if (tag == "END") {
            break;
        } else {
            fprintf(stderr, "unknown tag %s\n", tag.c_str());
            return 2;
        }
    }
    return 0;
}
