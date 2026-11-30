"""Janela GTK de teste: um campo e um botão "Salvar" que grava o texto."""
import sys

import gi

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk  # noqa: E402

out = sys.argv[1]
win = Gtk.Window(title="Ultron Teste")
box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
entry = Gtk.Entry()
button = Gtk.Button(label="Salvar")


def save(*_):
    with open(out, "w", encoding="utf-8") as fh:
        fh.write(entry.get_text())


button.connect("clicked", save)
box.add(entry)
box.add(button)
win.add(box)
win.set_default_size(320, 120)
win.connect("destroy", Gtk.main_quit)
win.show_all()
entry.grab_focus()
Gtk.main()
