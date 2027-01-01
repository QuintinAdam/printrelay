# PrintRelay Python / FastAPI Backend Template

Minimal FastAPI backend implementing the **PrintRelay v1** hardware protocol, plus a pure-stdlib local IPC client script.

## Quick Start

```bash
python3 -m venv .venv
source .venv/bin/activate
pip install -r requirements.txt
uvicorn main:app --host 127.0.0.1 --port 8000
```

## Local IPC Example

With `printrelay-agent serve` running, pass the path to its `ipc.json`:

```bash
python3 local_ipc_example.py /path/to/ipc.json
```

## License

MIT
