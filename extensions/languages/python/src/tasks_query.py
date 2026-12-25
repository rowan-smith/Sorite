# Lists the unfinished asyncio tasks of the running event loop.
#
# Evaluated by the debugger in the paused program, only when the person
# presses Read Tasks. It imports nothing but `sys`, awaits nothing and
# changes nothing. The answer is lines of tab-separated fields, in
# hexadecimal so that no debugger's quoting changes them:
#   T <name> <current> <what it awaits> <places of the tasks it waits for>
#   F <line> <function> <file>          a step of the task above
#   D <tasks left out>
def read(limit):
    import sys

    asyncio = sys.modules.get("asyncio")
    if asyncio is None:
        return None
    try:
        loop = asyncio.get_running_loop()
    except RuntimeError:
        return None

    def line(*fields):
        texts = (str(field) for field in fields)
        lines.append("\t".join("".join(c if c >= " " else " " for c in t) for t in texts))

    lines = []
    current = asyncio.current_task(loop)
    tasks = sorted(asyncio.all_tasks(loop), key=lambda t: (t is not current, str(t.get_name())))
    places = {id(task): place for place, task in enumerate(tasks[:limit])}
    for task in tasks[:limit]:
        future = getattr(task, "_fut_waiter", None)
        parts = getattr(future, "_children", None) or [future]
        waits_for = [str(places[id(part)]) for part in parts if id(part) in places]
        awaits = "" if future is None else type(future).__name__
        line("T", task.get_name(), int(task is current), awaits, " ".join(waits_for))
        step = task.get_coro()
        for _ in range(20):
            code = getattr(step, "cr_code", None)
            if code is None:
                break
            place = step.cr_frame.f_lineno if step.cr_frame is not None else 0
            line("F", place, getattr(code, "co_qualname", code.co_name), code.co_filename)
            step = step.cr_await
    line("D", len(tasks) - len(tasks[:limit]))
    return "\n".join(lines).encode("utf-8", "replace").hex()
