# 字型包工具的執行環境（add-glyphs.sh、build-packs.sh 使用）。freetype-py 2.5.1 內附 FreeType 2.13.2；
# 以它重跑 tools/ttf2fnt.py，既有 1675 字與入庫的 atlas 逐位元相同（2026-12-10 核對）。
FROM python:3.12-slim
RUN pip install --no-cache-dir freetype-py==2.5.1
