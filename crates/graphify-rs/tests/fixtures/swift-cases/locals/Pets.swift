struct Dog { func speak() -> Int { 1 } }
struct Cat { func speak() -> Int { 2 } }

func g() -> Int {
    let pet = Cat()
    return pet.speak()
}

func h() -> Int {
    let pet = Dog()
    return pet.speak()
}
