class Cache {
  var storage: [String: Int] = [:]
  func get(_ key: String) -> Int? { storage[key] }
  func set(_ key: String, _ value: Int) { storage[key] = value }
}
