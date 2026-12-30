class Base:
    def ping(self) -> int:
        return 1


def outer() -> int:
    def inner() -> int:
        return 2
    return inner()
