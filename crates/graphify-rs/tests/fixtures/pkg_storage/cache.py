class Cache:
    def __init__(self):
        self.storage = {}

    def get(self, key):
        return self.storage[key]

    def set(self, key, value):
        self.storage[key] = value
