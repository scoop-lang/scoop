# scoop.crypto

密码学基础库，提供摘要、HMAC、认证加密、签名、密钥、X.509 证书与 JWS。原生密码学操作通过配套 OpenSSL 资源实现，业务层使用普通 Scoop 类型和明确的资源所有权。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 摘要与随机字节 | `digest`、`Digest`、`DigestAlgorithm`、`secureRandomBytes` |
| 消息认证 | `SecretKey`、`hmac`、`verifyHmac` |
| 认证加密 | `AeadAlgorithm`、`encrypt`、`decryptOrNone` |
| 签名与密钥 | `PrivateKey`、`PublicKey`、`sign`、`verify` |
| 证书与信任 | `scoop.crypto.x509`、`Certificate`、`TrustStore` |
| JWS／JWK | `scoop.crypto.jws`、compact 签名与验证、`importJwk` |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.std" = "0.1.0"
"scoop:scoop.crypto" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.crypto.*
import scoop.text.toHexString

fun main() {
    println(digest(DigestAlgorithm.Sha256, "abc".toByteArray()).toHexString())
}
```

## 使用约定

一次性摘要返回独立字节数组；增量摘要通过 `Digest.update` 和 `finish` 使用同一实例。密钥、证书、信任库及增量 native 状态按各自 Closeable 合同释放，优先使用 `use`。

验证失败与操作失败分别表达：签名／认证验证的正常不匹配按返回类型处理，原生或参数错误仍报告。算法、nonce、tag、密钥种类和证书用途以实际声明为准。

TLS 连接由 `scoop.tls` 处理；JSON Web Signature 验证的结果不替应用验证业务字段或决定业务权限。

## 示例与参考

- [摘要与 HMAC 示例](examples/README.md)
- [密码学规范](../../../docs/specs/SCOOP-CRYPTO-SPEC.md)
- [TLS](../scoop.tls/README.md)
