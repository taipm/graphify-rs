LIMIT = 100


class Counter:
    def __init__(self) -> None:
        self.value = 0

    def bump(self) -> int:
        self.value += 1
        return normalize(self.value)


def normalize(v: int) -> int:
    return v % LIMIT
