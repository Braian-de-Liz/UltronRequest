"""Fala uma frase com a voz do Ultron, clonada no Voice Studio.

Uso (é o que o `ULTRON_TTS_CMD` chama, uma frase por vez):

    python ultron-speak.py "texto a falar"

Pede o áudio à API local do Voice Studio (`POST /v1/audio/speech`, compatível
com a da OpenAI), toca e só então sai: o Ultron interrompe a fala matando este
processo. Sem o Voice Studio aberto, cai na voz do sistema para nunca ficar mudo.

Variáveis:
    ULTRON_VOICE_URL      endereço do Voice Studio (padrão http://127.0.0.1:3900)
    ULTRON_VOICE_PROFILE  nome do perfil de voz no Voice Studio (padrão "ultron")
"""

import json
import os
import shutil
import subprocess
import sys
import tempfile
import urllib.request

URL = os.environ.get("ULTRON_VOICE_URL", "http://127.0.0.1:3900").rstrip("/")
PROFILE = os.environ.get("ULTRON_VOICE_PROFILE", "ultron")
# A primeira síntese carrega o modelo; as seguintes são rápidas.
TIMEOUT_S = 120


def synthesize(text: str) -> bytes:
    body = json.dumps(
        {"model": "omnivoice", "input": text, "voice": PROFILE, "response_format": "wav"}
    ).encode()
    req = urllib.request.Request(
        f"{URL}/v1/audio/speech", body, {"Content-Type": "application/json"}
    )
    with urllib.request.urlopen(req, timeout=TIMEOUT_S) as res:
        return res.read()


def play(wav: bytes) -> None:
    fd, path = tempfile.mkstemp(suffix=".wav")
    try:
        with os.fdopen(fd, "wb") as f:
            f.write(wav)
        if sys.platform == "win32":
            import winsound

            winsound.PlaySound(path, winsound.SND_FILENAME)
            return
        for player in (["afplay"], ["paplay"], ["aplay", "-q"]):
            if shutil.which(player[0]):
                subprocess.run([*player, path], check=False)
                return
        raise RuntimeError("nenhum player de áudio encontrado")
    finally:
        os.unlink(path)


def system_voice(text: str) -> None:
    if sys.platform == "win32":
        # Com -Command o PowerShell não entrega os argumentos seguintes em
        # $args: a frase vai por variável de ambiente.
        script = (
            "Add-Type -AssemblyName System.Speech;"
            "$s = New-Object System.Speech.Synthesis.SpeechSynthesizer;"
            "$v = $s.GetInstalledVoices() | Where-Object { $_.Enabled -and"
            " $_.VoiceInfo.Culture.Name -eq 'pt-BR' } | Select-Object -First 1;"
            "if ($v) { $s.SelectVoice($v.VoiceInfo.Name) };"
            "$s.Speak($env:ULTRON_TTS_TEXT)"
        )
        subprocess.run(
            ["powershell", "-NoProfile", "-NonInteractive", "-Command", script],
            env={**os.environ, "ULTRON_TTS_TEXT": text},
            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
            check=False,
        )
    elif shutil.which("say"):
        subprocess.run(["say", text], check=False)
    elif shutil.which("espeak-ng"):
        subprocess.run(["espeak-ng", "-v", "pt-br", text], check=False)


def main() -> int:
    text = " ".join(sys.argv[1:]).strip()
    if not text:
        return 0
    try:
        play(synthesize(text))
    except Exception as err:  # Voice Studio fechado, perfil inexistente, sem player...
        print(f"voz do Ultron indisponível ({err}); usando a do sistema", file=sys.stderr)
        system_voice(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())
