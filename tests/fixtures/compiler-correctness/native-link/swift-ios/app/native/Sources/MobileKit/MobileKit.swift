import CryptoKit
import Foundation

@c(mobile_digest_byte)
public func digestByte() -> Int32 {
    SHA256.hash(data: Data("abc".utf8)).withUnsafeBytes { Int32($0[0]) }
}
