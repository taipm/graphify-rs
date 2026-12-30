struct Client {
    let store: Store
    func load() -> Int {
        store.fetch()
    }
    func typed() -> Int {
        Remote.ready()
    }
}
