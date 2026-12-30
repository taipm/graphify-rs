protocol Runnable {
    func run() -> Int
}

struct App: Runnable {
    func run() -> Int {
        var c = Counter()
        let v = c.bump()
        return helper(v)
    }
}

func helper(_ v: Int) -> Int {
    return normalize(v) + 1
}
