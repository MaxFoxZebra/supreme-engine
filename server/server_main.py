"""PyInstaller entry point for CV Studio's Python side: what draws the pages.

  --worker         answer the app, or an AI client's server, over a pipe
                   (worker.py): no port
  --mcp            what AI clients were told to start before 0.51: it hands
                   over to the program that answers them now, beside this one
"""
import multiprocessing
import subprocess
import sys


def hand_over(args: list[str]) -> int:
    from studio_core import connectors
    program = connectors.mcp_program()
    if not program.is_file():
        print("CV Studio is not all here. Reinstall it.", file=sys.stderr)
        return 1
    return subprocess.call([str(program), *args])


if __name__ == "__main__":
    multiprocessing.freeze_support()   # a frozen app will fork-bomb itself without this
    given = sys.argv[1:]
    if "--mcp" in given:
        sys.exit(hand_over([a for a in given if a != "--mcp"]))
    import worker
    sys.exit(worker.main([a for a in given if a != "--worker"]))
