#!/bin/sh
cd "$(dirname "$0")" || exit 1
reply() { printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$1"; }
say() {
    printf '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"gem","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"%s"}}}}\n' "$1"
}
finish() { say "$1"; reply '{"stopReason":"end_turn"}'; }
while IFS= read -r line; do
    printf '%s\n' "$line" >> agy.said
    case "$line" in
        *'"outcome":"cancelled"'*) echo cancelled > agy.withdrawn; continue ;;
        *'"method":"session/cancel"'*) reply '{"stopReason":"cancelled"}'; continue ;;
        *'"optionId":"once"'*) finish "Approved."; continue ;;
        *'"optionId":"no"'*) finish "Declined."; continue ;;
    esac
    id=$(printf '%s' "$line" | sed -E 's/^.*"id":([0-9]+),.*$/\1/')
    case "$line" in
        *'"initialize"'*) reply '{"protocolVersion":1,"agentCapabilities":{"loadSession":true,"promptCapabilities":{"image":true},"mcpCapabilities":{"http":true}}}' ;;
        *'"session/new"'*) reply '{"sessionId":"gem","models":{"availableModels":[{"modelId":"gemini-4-neon-medium","name":"Gemini Neon (Medium)"},{"modelId":"gemini-4-neon-low","name":"Gemini Neon (Low)"}]}}' ;;
        *'"session/load"'*'"sessionId":"gem"'*) if [ -f agy.missing ]; then echo '{"jsonrpc":"2.0","id":2,"error":{"code":-32002,"message":"Session not found"}}'; continue; fi; say "Old replay."; reply '{}'; resumed=yes ;;
        *'"session/set_model"'*'"gemini-4-neon-medium"'*) reply '{}' ;;
        *'"session/set_model"'*'"gemini-4-neon-low"'*) low=yes; reply '{}' ;;
        *'"session/prompt"'*'Which model'*) finish "$low" ;;
        *'"session/prompt"'*'Pack boots'*) finish "$(cat notion.plan)" ;;
        *'"session/prompt"'*'verify approval'*)
            echo '{"jsonrpc":"2.0","method":"session/request_permission","id":"p","params":{"sessionId":"gem","toolCall":{"name":"run_command","title":"Run echo","rawInput":{"CommandLine":"echo approval"}},"options":[{"optionId":"forever","kind":"allow_always"},{"optionId":"once","kind":"allow_once"},{"optionId":"no","kind":"reject_once"}]}}' ;;
        *'"session/prompt"'*'wait indefinitely'*)
            echo '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"gem","update":{"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"HIDDEN reasoning"}}}}'
            echo '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"gem","update":{"sessionUpdate":"tool_call","kind":"execute","toolCallId":"HIDDEN id","rawInput":"HIDDEN args"}}}'
            echo '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"gem","update":{"sessionUpdate":"tool_call_update","toolCallId":"HIDDEN id","status":"failed","rawOutput":"HIDDEN output"}}}'
            say "Waiting."; echo started > agy.wait ;;
        *'"session/prompt"'*) if [ "$resumed" = yes ]; then finish "Resumed."; else say "Gemini "; finish "here."; fi ;;
        *) exit 1 ;;
    esac
done
