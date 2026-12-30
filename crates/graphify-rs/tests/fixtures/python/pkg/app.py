from .util import Counter, normalize


def run() -> int:
    c = Counter()
    v = c.bump()
    return helper(v)


def helper(v: int) -> int:
    return normalize(v) + 1
