let limit = 100

struct Counter {
    var value = 0

    mutating func bump() -> Int {
        value += 1
        return normalize(value)
    }
}

func normalize(_ v: Int) -> Int {
    return v % limit
}
