// Asks Apple's own on-device model. Reads one JSON object per line on stdin: {"id":"..","system":"..","text":".."}
// and prints one JSON object per line with the reply, the time to the first action, and the total time.
import Foundation
import FoundationModels

let model = SystemLanguageModel.default
func out(_ d: [String: Any]) { print(String(data: try! JSONSerialization.data(withJSONObject: d, options: [.sortedKeys]), encoding: .utf8)!); fflush(stdout) }
var context = "unknown"
do { context = "\(try await model.contextSize)" } catch { context = "error: \(error)" }
out(["availability": "\(model.availability)", "context": context, "os": ProcessInfo.processInfo.operatingSystemVersionString])
guard case .available = model.availability else { exit(3) }

while let l = readLine() {
    guard let j = try? JSONSerialization.jsonObject(with: Data(l.utf8)) as? [String: Any], let text = j["text"] as? String else { continue }
    let s = LanguageModelSession(instructions: j["system"] as? String ?? "")
    s.prewarm()
    try? await Task.sleep(for: .milliseconds(1500))
    let t = Date()
    var said = "", first: Double? = nil, act: Double? = nil
    do {
        for try await p in s.streamResponse(to: text, options: GenerationOptions(sampling: .greedy, maximumResponseTokens: 200)) {
            said = p.content
            if first == nil { first = Date().timeIntervalSince(t) }
            if act == nil && said.contains("}") { act = Date().timeIntervalSince(t) }
        }
        out(["id": j["id"] ?? "", "said": said, "first": first ?? -1, "act": act ?? -1, "end": Date().timeIntervalSince(t)])
    } catch { out(["id": j["id"] ?? "", "error": "\(error)"]) }
}
