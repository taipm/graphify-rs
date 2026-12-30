from .base import Base, outer
import base as sibling


def deco(fn):
    return fn


@deco
class Child(Base):
    def ping(self) -> int:
        return outer()


def annotated(value: Base) -> Base:
    return value
