# Gera docs/MANUAL.pdf a partir de docs/MANUAL.md: Markdown -> HTML A4 ->
# PDF pelo Edge headless (Windows), com perfil temporário apagado no fim.
# Precisa do pacote markdown (pip install markdown, num venv ou --target).
# Uso: python scripts/manual-pdf.py docs/MANUAL.md docs/MANUAL.pdf <pasta temporária>
# Bloco de código dentro de item de lista sai em linha no PDF (limitação do
# Python-Markdown): no MANUAL.md, deixe os blocos fora das listas.
import os, re, subprocess, sys, shutil, tempfile, time
import markdown

# Caminhos absolutos: o Edge resolve um --print-to-pdf relativo a partir da
# pasta dele, não desta, e o PDF não era gravado (o "ok" mostrava o antigo).
src, out, tmp = (os.path.abspath(p) for p in sys.argv[1:4])
md = open(src, encoding="utf-8").read()
# Links relativos para outros .md não funcionam no PDF: viram só o texto.
md = re.sub(r"\[([^\]]+)\]\((?!https?://)[^)]+\.md\)", r"\1", md)
body = markdown.markdown(md, extensions=["tables", "fenced_code", "sane_lists"])
css = """
@page { size: A4; margin: 15mm 14mm 16mm; }
body { font: 10.2pt/1.5 'Segoe UI', Arial, sans-serif; color: #1d1d1f; }
h1 { font-size: 20pt; border-bottom: 3px solid #f5a524; padding-bottom: 6px; }
h2 { font-size: 14pt; margin-top: 20px; border-bottom: 1px solid #ddd; padding-bottom: 3px; page-break-after: avoid; }
h3 { font-size: 11.5pt; page-break-after: avoid; }
table { border-collapse: collapse; width: 100%; font-size: 9pt; margin: 6px 0 10px; }
th { background: #f1f3f5; text-align: left; }
th, td { border: 1px solid #dee2e6; padding: 4px 6px; vertical-align: top; }
tr { page-break-inside: avoid; }
pre { background: #f8f9fa; border: 1px solid #e9ecef; padding: 7px 9px; font-size: 8.4pt; white-space: pre-wrap; page-break-inside: avoid; }
code { font-family: Consolas, monospace; font-size: 8.8pt; }
a { color: #1864ab; text-decoration: none; }
"""
html = f'<!doctype html><html lang="pt-BR"><head><meta charset="utf-8"><title>Manual do Colmeia</title><style>{css}</style></head><body>{body}</body></html>'
page = os.path.join(tmp, "manual.html")
open(page, "w", encoding="utf-8").write(html)
edge = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"
profile = tempfile.mkdtemp(dir=tmp, prefix="edge-")
if os.path.exists(out):
    os.remove(out)
subprocess.run([edge, "--headless", "--disable-gpu", f"--user-data-dir={profile}", "--no-pdf-header-footer",
                f"--print-to-pdf={out}", "file:///" + page.replace("\\", "/")], check=True, timeout=120)
# No Windows o msedge.exe sai antes do processo headless terminar o PDF:
# espera o arquivo existir e o tamanho parar de mudar.
last = -1
for _ in range(120):
    size = os.path.getsize(out) if os.path.exists(out) else -1
    if size > 0 and size == last:
        break
    last = size
    time.sleep(0.5)
else:
    sys.exit(f"o Edge não gravou {out} em 60 s")
shutil.rmtree(profile, ignore_errors=True)
print("ok", out, os.path.getsize(out))
