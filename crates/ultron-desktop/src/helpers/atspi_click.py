"""Clica num elemento pelo nome acessível (AT-SPI), dentro da janela indicada.

Uso: atspi_click.py <título da janela> <nome do elemento>
Saída: 0 clicou (imprime o papel do elemento), 3 não achou, 4 sem pyatspi.
"""
import sys

try:
    import gi

    gi.require_version("Atspi", "2.0")
    import pyatspi
except Exception as exc:  # noqa: BLE001
    print(f"pyatspi indisponível: {exc}", file=sys.stderr)
    sys.exit(4)

TITLE = sys.argv[1].strip().lower()
NAME = sys.argv[2].strip().lower()
CLICK_ACTIONS = ("click", "press", "activate", "jump", "toggle")


def walk(node, depth=0):
    if node is None or depth > 40:
        return
    yield node
    for i in range(node.childCount):
        try:
            child = node.getChildAtIndex(i)
        except Exception:  # noqa: BLE001
            continue
        yield from walk(child, depth + 1)


frames = []
for app in pyatspi.Registry.getDesktop(0):
    if app is None:
        continue
    for i in range(app.childCount):
        win = app.getChildAtIndex(i)
        if win is not None and TITLE in (win.name or "").lower():
            frames.append(win)

if not frames:
    print("janela não encontrada na árvore de acessibilidade", file=sys.stderr)
    sys.exit(3)

for frame in frames:
    for node in walk(frame):
        if (node.name or "").strip().lower() != NAME:
            continue
        try:
            action = node.queryAction()
        except NotImplementedError:
            continue
        names = [action.getName(i) for i in range(action.nActions)]
        for i, n in enumerate(names):
            if n in CLICK_ACTIONS:
                action.doAction(i)
                print(node.getRoleName())
                sys.exit(0)
        if names:
            action.doAction(0)
            print(node.getRoleName())
            sys.exit(0)

print("elemento não encontrado", file=sys.stderr)
sys.exit(3)
