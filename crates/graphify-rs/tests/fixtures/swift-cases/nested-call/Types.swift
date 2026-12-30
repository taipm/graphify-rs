struct Outer {
    struct Inner {
        static func go() -> Int { 1 }
    }
}

func use() -> Int { Outer.Inner.go() }
