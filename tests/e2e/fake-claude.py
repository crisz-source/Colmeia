#!/usr/bin/env python3
"""Claude Code simulado para os testes do Colmeia (COLMEIA_CLAUDE_BIN).

Lê o arquivo de --settings que o Colmeia passa e dispara os mesmos hooks,
na mesma ordem, que o Claude Code real dispara numa tarefa:
SessionStart → UserPromptSubmit → PreToolUse → [Notification] → PostToolUse → Stop.

Gatilhos no texto da tarefa ou da pasta:
  PERMISSAO   pede permissão (Notification permission_prompt) e espera Enter
  DEMORADA    fica 60 s "trabalhando" (para testar o fechamento com agente ativo)
  --resume ID retoma a sessão ID (como o Claude real: mesmo session_id)
  untrusted   (no caminho da pasta) mostra o diálogo de confiança antes de tudo
  auth status responde loggedIn=false enquanto existir $E2E_TMP/sem-conta
"""
import json
import os
import subprocess
import sys
import time

args = sys.argv[1:]
# Subcomandos curtos das boas-vindas. Com o arquivo $E2E_TMP/sem-conta, diz
# que não há conta conectada (o teste do "Entrar na conta" cria e apaga).
if "--version" in args:
    print("9.9.9 (Claude Code)")
    sys.exit(0)
if args[:1] == ["auth"]:
    sem_conta = os.path.join(os.environ.get("E2E_TMP", "/nao-existe"), "sem-conta")
    print(json.dumps({"loggedIn": not os.path.exists(sem_conta), "authMethod": "claude.ai"}))
    sys.exit(0)
settings_path = args[args.index("--settings") + 1] if "--settings" in args else None
task = args[args.index("--") + 1] if "--" in args and args.index("--") + 1 < len(args) else None
hooks = {}
if settings_path:
    with open(settings_path) as f:
        hooks = json.load(f).get("hooks", {})
delay = float(os.environ.get("FAKE_CLAUDE_DELAY", "1.2"))
resume = args[args.index("--resume") + 1] if "--resume" in args else None
session = resume or f"fake-{os.getpid()}"


def fire(event, **extra):
    payload = {"hook_event_name": event, "session_id": session, "cwd": os.getcwd(), **extra}
    for group in hooks.get(event, []):
        for h in group.get("hooks", []):
            subprocess.run(["sh", "-c", h["command"]], input=json.dumps(payload).encode(), timeout=h.get("timeout", 10))


def say(text):
    sys.stdout.write(text + "\r\n")
    sys.stdout.flush()


def handle(prompt):
    fire("UserPromptSubmit", prompt=prompt)
    say(f"\x1b[38;5;214m●\x1b[0m trabalhando em: {prompt}")
    time.sleep(60 if "DEMORADA" in prompt else delay)
    fire("PreToolUse", tool_name="Bash", tool_input={"command": "true"})
    if "PERMISSAO" in prompt:
        fire("Notification", notification_type="permission_prompt", message="Claude needs your permission to use Bash")
        say("Permitir Bash? Enter para sim")
        sys.stdin.readline()
    fire("PostToolUse", tool_name="Bash")
    time.sleep(delay / 3)
    result = f"feito: {prompt}"
    say(result)
    fire("Stop", stop_hook_active=False, last_assistant_message=result)


say("\x1b[1mClaude simulado\x1b[0m")
if "untrusted" in os.getcwd():
    # Mesmo formato da TUI real: palavras posicionadas com CSI G.
    sys.stdout.write("\x1b[2GQuick\x1b[8Gsafety\x1b[15Gcheck\r\n\x1b[2G\x1b[1mYes,\x1b[7GI\x1b[9Gtrust\x1b[15Gthis\x1b[20Gfolder\x1b[0m\r\n")
    sys.stdout.flush()
    sys.stdin.readline()
if resume:
    say(f"Retomando sessão {resume}")
fire("SessionStart", source="resume" if resume else "startup")
if task:
    handle(task)
for line in sys.stdin:
    line = line.strip()
    if line:
        handle(line)
fire("SessionEnd", reason="prompt_input_exit")
