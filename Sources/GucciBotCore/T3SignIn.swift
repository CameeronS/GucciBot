import CryptoKit
import Foundation
import Network

/// T3 Code's approval for this app to connect directly. The user grants it once in the browser;
/// it lasts 30 days and can be revoked in T3 Code's Settings, Sharing & access.
public struct T3Credential: Codable, Sendable {
    let token: String
    let expires: Date

    public static func load(from file: URL) -> T3Credential? {
        guard let data = try? Data(contentsOf: file),
              let saved = try? JSONDecoder().decode(T3Credential.self, from: data), saved.expires > Date()
        else { return nil }
        return saved
    }

    /// Only this Mac account can read the file, the way command line tools keep their sign-ins.
    public func save(to file: URL) throws {
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try? FileManager.default.removeItem(at: file)
        guard FileManager.default.createFile(
            atPath: file.path, contents: try JSONEncoder().encode(self), attributes: [.posixPermissions: 0o600])
        else { throw T3Error("I couldn't save the T3 Code sign-in.") }
    }

    public func connection() -> T3Connection? {
        T3SignIn.localServer.map { T3Connection(origin: $0, token: token) }
    }
}

public enum T3SignIn {
    /// Where T3 Code is listening on this Mac.
    static var localServer: URL? {
        let home = ProcessInfo.processInfo.environment["T3CODE_HOME"] ?? NSHomeDirectory() + "/.t3"
        struct Runtime: Decodable { let port: Int }
        return (try? Data(contentsOf: URL(fileURLWithPath: home + "/userdata/server-runtime.json")))
            .flatMap { try? JSONDecoder().decode(Runtime.self, from: $0) }
            .flatMap { URL(string: "http://127.0.0.1:\($0.port)") }
    }

    /// Opens T3 Code's approval page and waits for the answer.
    public static func run(open: @Sendable (URL) -> Void) async throws -> T3Credential {
        guard let server = localServer else { throw T3Error("T3 Code isn't running on this Mac.") }
        let listener = try CallbackListener()
        defer { listener.cancel() }
        let redirect = "http://127.0.0.1:\(try await listener.port())/callback"

        struct Client: Decodable { let client_id: String }
        var register = URLRequest(url: server.appending(path: "oauth/mcp/register"))
        register.httpMethod = "POST"
        register.setValue("application/json", forHTTPHeaderField: "Content-Type")
        register.httpBody = try JSONSerialization.data(withJSONObject: [
            "client_name": "GucciBot", "redirect_uris": [redirect], "token_endpoint_auth_method": "none",
        ])
        let client: Client = try await fetch(register)

        let verifier = random(), state = random()
        let resource = server.appending(path: "mcp").absoluteString
        open(server.appending(path: "oauth/mcp/authorize").appending(queryItems: [
            .init(name: "response_type", value: "code"), .init(name: "client_id", value: client.client_id),
            .init(name: "redirect_uri", value: redirect), .init(name: "state", value: state),
            .init(name: "code_challenge", value: Data(SHA256.hash(data: Data(verifier.utf8))).base64URL),
            .init(name: "code_challenge_method", value: "S256"), .init(name: "resource", value: resource),
        ]))

        let answer = try await listener.answer(state: state)
        guard let code = answer["code"] else {
            throw T3Error(answer["error"] == "access_denied" ? "You didn't approve GucciBot." : "T3 Code didn't approve GucciBot.")
        }
        struct Token: Decodable { let access_token: String; let expires_in: Double }
        var exchange = URLRequest(url: server.appending(path: "oauth/mcp/token"))
        exchange.httpMethod = "POST"
        exchange.setValue("application/x-www-form-urlencoded", forHTTPHeaderField: "Content-Type")
        exchange.httpBody = Data(form([
            "grant_type": "authorization_code", "code": code, "redirect_uri": redirect,
            "client_id": client.client_id, "code_verifier": verifier, "resource": resource,
        ]).utf8)
        let token: Token = try await fetch(exchange)
        return T3Credential(token: token.access_token, expires: Date().addingTimeInterval(token.expires_in))
    }

    private static func fetch<T: Decodable>(_ request: URLRequest) async throws -> T {
        let (data, response) = try await URLSession.shared.data(for: request)
        guard (200..<300).contains((response as! HTTPURLResponse).statusCode) else {
            throw T3Error("T3 Code refused the sign-in.")
        }
        return try JSONDecoder().decode(T.self, from: data)
    }

    static func form(_ fields: [String: String]) -> String {
        let safe = CharacterSet.alphanumerics.union(.init(charactersIn: "-._~"))
        return fields.map { "\($0)=\($1.addingPercentEncoding(withAllowedCharacters: safe)!)" }.joined(separator: "&")
    }

    private static func random() -> String {
        Data((0..<32).map { _ in UInt8.random(in: .min ... .max) }).base64URL
    }
}

extension Data {
    var base64URL: String {
        base64EncodedString().replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
    }
}

/// Waits on this Mac only for the browser to come back from the approval page.
private final class CallbackListener: Sendable {
    private let listener: NWListener
    private let requests: AsyncStream<[String: String]>

    init() throws {
        let parameters = NWParameters.tcp
        parameters.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: .any)
        listener = try NWListener(using: parameters)
        let (stream, feed) = AsyncStream.makeStream(of: [String: String].self)
        requests = stream
        listener.newConnectionHandler = { connection in
            connection.start(queue: .global())
            connection.receive(minimumIncompleteLength: 1, maximumLength: 16_384) { data, _, _, _ in
                let line = String(decoding: data ?? Data(), as: UTF8.self).prefix { !$0.isNewline }
                let target = line.split(separator: " ").dropFirst().first.map(String.init) ?? ""
                let isCallback = target.hasPrefix("/callback?")
                let page = "<!doctype html><meta charset=utf-8><title>GucciBot</title><body style='font:18px system-ui;padding:3em'>"
                    + (isCallback ? "All set. You can close this tab and go back to GucciBot." : "Nothing here.")
                let reply = "HTTP/1.1 \(isCallback ? "200 OK" : "404 Not Found")\r\nContent-Type: text/html\r\n"
                    + "Content-Length: \(page.utf8.count)\r\nConnection: close\r\n\r\n\(page)"
                connection.send(content: Data(reply.utf8), completion: .contentProcessed { _ in connection.cancel() })
                guard isCallback else { return }
                let items = URLComponents(string: target)?.queryItems ?? []
                feed.yield(Dictionary(items.map { ($0.name, $0.value ?? "") }) { first, _ in first })
            }
        }
    }

    func port() async throws -> UInt16 {
        try await withCheckedThrowingContinuation { done in
            listener.stateUpdateHandler = { [listener] state in
                switch state {
                case .ready: listener.stateUpdateHandler = nil; done.resume(returning: listener.port!.rawValue)
                case .failed(let error): listener.stateUpdateHandler = nil; done.resume(throwing: error)
                default: break
                }
            }
            listener.start(queue: .global())
        }
    }

    /// The first answer that carries our own secret, so no other page can slip one in.
    func answer(state: String) async throws -> [String: String] {
        try await withThrowingTaskGroup(of: [String: String].self) { group in
            group.addTask { [requests] in
                for await request in requests where request["state"] == state { return request }
                throw CancellationError()
            }
            group.addTask {
                try await Task.sleep(for: .seconds(300))
                throw T3Error("The T3 Code approval timed out. Try connecting again.")
            }
            defer { group.cancelAll() }
            return try await group.next()!
        }
    }

    func cancel() { listener.cancel() }
}
