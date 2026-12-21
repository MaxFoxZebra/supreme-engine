"""PyInstaller entry point for CV Studio's Python side.

One binary, three modes:
  --mcp            speak MCP over stdio, for Claude Desktop and other AI clients
  --worker         answer the desktop app over a pipe (worker.py): no port
  (default)        run the local HTTP server, for development and scripts
"""
import time

STARTED = time.time()   # before any import of ours: how long those take is in the log

import multiprocessing  # noqa: E402
import sys  # noqa: E402

if __name__ == "__main__":
    multiprocessing.freeze_support()   # a frozen app will fork-bomb itself without this
    if "--mcp" in sys.argv:
        argv = [a for a in sys.argv[1:] if a != "--mcp"]
        workspace = client = None
        for i, a in enumerate(argv):
            if a in ("--workspace", "--career-dir") and i + 1 < len(argv):
                workspace = argv[i + 1]
            # Which client is about to drive us. The app knows, because it
            # wrote the config; this is how it says so.
            elif a == "--client" and i + 1 < len(argv):
                client = argv[i + 1]
        import mcp_server
        sys.exit(mcp_server.main(workspace, client))
    if "--worker" in sys.argv:
        import studio
        studio.STARTED = STARTED
        import worker
        sys.exit(worker.main([a for a in sys.argv[1:] if a != "--worker"]))
    import studio
    studio.STARTED = STARTED
    sys.exit(studio.main())
