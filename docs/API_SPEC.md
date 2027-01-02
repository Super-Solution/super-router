# SuperRouter API 與事件規格

> 實作進度：本文件保留完整目標設計；P1 採用的收斂決策見 [ADR 0001](adr/0001-p0-baseline.md)，已實作 API 見 [OpenAPI](generated/openapi.json)，驗證範圍見 [P1 紀錄](P1_VALIDATION.md)。

版本：0.1 · 2026-11-04 · 提案，尚無可呼叫端點

依據：[PRD](PRD.md)、[架構](ARCHITECTURE.md)、[資料模型](DATA_MODEL.md)。本文件是人工可讀契約；P0 後續需建立可執行 schema／OpenAPI，不能把下列 JSON 當成已發佈 SDK。

## 1. 共通契約

- Base path：`/v1`；JSON 欄位採 snake_case，未知欄位預設拒絕，欄位名稱區分大小寫（`MESSAGES` 不是 `messages`，在四個後端都一樣回 `invalid_request`）。整數欄位接受數值上是整數的寫法（`30000`、`3e4`、`30000.0` 都是 30000，與以 double 讀數字的參考實作一致），`100.5` 不行。字串裡成對以外的代理字元（如 `"\ud800"`）與超出 double 範圍的數字（`1e400`）一律回 `invalid_request`，不會被悄悄改成 U+FFFD 或 `null`；請求本文不是合法 UTF-8（或以 BOM 開頭）回 `invalid_json`，四個後端一致。JSON Schema 內的數字在計算冪等雜湊時一律照 JavaScript 的寫法（`1.0` 與 `1` 相同，大於 2^53 的整數取最接近的 double），所以同一個請求在任何後端的雜湊相同（`conformance/text.v1.json`）。時間為 UTC RFC 3339，金額 atoms 為十進位整數字串。
- `Authorization: Bearer <key>`；key 決定 workspace、environment 與 scopes。一般 serving 請求不接受任意 workspace override。
- 角色：`invoke`、`service:write`、`routing:write`、`billing:read`、`billing:write`、`connection:write`、`operations:read`、`platform:operate`。Scope 之外仍檢查資源歸屬與 customer 綁定。
- 伺服器產生 `X-Request-Id`；呼叫端 trace ID 只能作關聯欄位，不能覆寫帳務主鍵。
- 列表接受 `limit`（預設 50，上限 100）、不透明 `cursor`；回傳 `data`、`next_cursor`。時間篩選為 `[from, to)`，排序以時間加 ID 穩定分頁。
- 可變管理資源使用 ETag／If-Match；revision 不符回 412。發布後版本不可 PATCH。
- 金額格式：`{"asset":"credit:workspace-demo","atoms":"1200000000","scale":9}`。asset ID 與 scale 必須符合伺服器登錄值，呼叫端不可自行改精度。
- P1/P2 僅 `payer_mode: developer`。Cloud 的 platform billing leg 由伺服器決定；`customer_id` 只指定已授權 customer_sale，不可選取其他開發者的平台帳戶。

## 2. 冪等與結果保留

所有產生扣款、授額、發布或取消的 POST 要求 `Idempotency-Key`。範圍為 workspace、environment、operation、key；伺服器對 canonical body 計算 keyed digest。

- 相同 key／body：返回既有資源與狀態，不發出第二次上游呼叫。
- 相同 key／不同 body：409 `idempotency_conflict`。
- 保存至少 24 小時；仍執行中或 pending 的 key 不得過期。付款／journal business keys 另有長期唯一性，不隨 24 小時窗口移除。
- 已完成非串流回答只有在明確啟用內容保留時才可重播。預設內容未保存時，重送回 303 與 `Location: /v1/requests/{id}`，查狀態但不重建回答。
- 已執行的串流重送也回 303；P1 不支援 SSE resume 或完整重播，忽略重送前已收到的內容由 App 自行處理。
- 24 小時後新 key／已過期 key 可能建立新請求，SDK 不可默默更換 key 重試不明結果。

## 3. Serving endpoints

| Method / path | Scope | 說明 |
| --- | --- | --- |
| `GET /v1/services` | invoke | 可呼叫的已發布 Services，不暴露管理設定與成本；含 `reasoning.levels`（見 3.1.1） |
| `GET /v1/services/{id}` | invoke | 能力、輸入限制、售價摘要、active version。設計項目，尚未實作：四個伺服器只有清單 `GET /v1/services`，單一 Service 回 404 |
| `GET /v1/models` | invoke | 已授權的公開模型資訊。只有 Super Router Cloud 提供；自架的四個伺服器（TypeScript、Go、Rust、Python）沒有這個端點，回 404 |
| `POST /v1/inferences` | invoke | 執行 Service，支援 JSON／SSE |
| `GET /v1/requests/{id}` | invoke 或 operations:read | 本 key 可見的請求狀態；管理員額外取得 trace |
| `POST /v1/requests/{id}/cancel` | invoke | 請求取消；202 表示已接受，非上游停止或退款完成 |

### 3.1 推論請求

```json
{
  "service": "svc_customer_support",
  "service_version": 1,
  "customer_id": "cus_demo",
  "payer_mode": "developer",
  "input": {
    "messages": [{"role": "user", "content": "請說明如何開始使用。"}]
  },
  "limits": {
    "max_output_tokens": 512,
    "timeout_ms": 30000,
    "max_charge": {"asset": "credit:workspace-demo", "atoms": "2000000000", "scale": 9}
  },
  "stream": false
}
```

`service` 必填 ID；`service_version` 省略時解析 active version 並固定。`customer_id` 在 Service 有 customer_sale 時必填，且只允許可信伺服器代理或綁定該 customer 的 key。`max_charge` 限制 customer_sale；不改寫平台價目、供應預算或 routing policy。App 可降低限制，不可提升 Service 上限。

`input.messages` 至少一則；則數和每則的字數沒有上限，整個請求的大小由本文上限管（見下），允許 system／user／assistant 的文字；structured output 另由 schema capability 定義，不接受任意 Provider 原生參數；只有宣告支援 `structured_output` 的供應商轉接器會收到 `response_format`，其餘回 422 `unsupported_capability`。限制超出支援範圍回 422。結構化輸出（`conformance/contracts.v1.json`、`conformance/tools.v1.json`）：OpenAI Responses 與 Anthropic Messages 現在都宣告 `structured_output`（Gemini 在 Rust、Go 本來就有）。OpenAI 轉成 `text.format`（`type: json_schema`、`name`、`schema`、`description`，且一律 `strict: true`，因為路由器承諾 schema 一定被強制）；Anthropic 轉成 `output_config.format`（`type: json_schema`、`schema`；官方 API 沒有名稱、描述與 strict 的位置，所以只送 schema）。寫法依兩家官方文件確認，但只用固定的測試資料驗證，未對真實上游驗證。OpenAI 的 strict 模式要求每個物件列出全部屬性並關閉 `additionalProperties`，不符的 schema 會被上游以 400 拒絕，對呼叫者就是 `upstream_http_400`（請求本身被拒，不重試）。模型拒答（Anthropic 的 `stop_reason: refusal`）或輸出被 `max_output_tokens` 截斷時，內容不保證符合 schema，仍會照實計費；呼叫者要自己驗證回傳文字。

工具呼叫（TypeScript 參考實作、Go 與 Rust 資料平面）：`input.tools`（個數沒有上限，`name`、`description`、`input_schema`）與 `input.tool_choice`（`auto`、`none`、`required` 或 `{ "name": ... }`）。assistant 訊息可帶 `tool_calls`（`id`、`name`、`arguments` 為 JSON 物件字串），結果以 `{ "role": "tool", "tool_call_id": ..., "content": ..., "is_error": ... }` 回傳；每個結果必須對應先前的呼叫，每個呼叫都必須有結果。user 訊息的 `content` 也可以是 `text` 與 `image`（`https:` 或 base64 的 png、jpeg、gif、webp）組成的陣列。音訊與檔案尚不支援。

串流事件新增 `output.tool_call.delta`（`index`、首個事件帶 `id` 與 `name`、`arguments_delta`）與 `output.tool_call.completed`（完整的呼叫，僅在模型正常結束時送出，被截斷的呼叫不會送出）。`request.completed`／`request.failed` 新增 `finish_reason`（`stop`、`length`、`tool_calls`，以及 Rust／Go 的 `content_filter`：供應商的內容政策中止了回答）與 `usage`。非串流回應的 `output.tool_calls` 與 `finish_reason` 語意相同。

沒有宣告 tools 的請求，其 canonical JSON 與冪等摘要完全不變。Provider 必須宣告 `capabilities.tools`／`capabilities.images`；沒有任何可用 offering 時回 422 `unsupported_capability`，且不會預留任何款項。`POST /v1/inferences` 的請求本文上限預設 10 MiB，可改（`maxInferenceBodyBytes`／`MaxInferenceBodyBytes`／`max_inference_body_bytes`，Go、Rust、Python 的伺服器程式讀 `SUPERROUTER_MAX_BODY_BYTES`，256000 到 67108864），驗證身分後才讀取；其他路由維持 256 KB。對話訊息、工具、每則的字數、工具參數與描述、內容片段數都不另設上限，模型與供應商自己的限制照舊。Go 與 Rust 資料平面以 `conformance/tools.v1.json` 對照參考實作（合約解析、canonical JSON、OpenAI／Anthropic 的請求本文與串流解析）；Python 資料平面尚未實作工具呼叫，收到這些欄位會以 `invalid_request` 拒絕。

取樣、推理與標籤（四種語言的資料平面皆解析，`conformance/contracts.v1.json`）：請求頂層可帶 `sampling`（`temperature` 0 到 2、`top_p` 大於 0 且至多 1、`stop` 最多 4 個各 1 到 64 字元的字串、`seed` 安全整數；至少一項）、`reasoning_effort`（`low`、`medium`、`high`）與 `tags`（1 到 16 組名稱／值，名稱 `[A-Za-z0-9_.:-]{1,64}`，值 1 到 256 字元且不含控制字元）。省略這些欄位時 canonical JSON 與冪等摘要完全不變。每個控制項都是 provider 的一項 `capabilities`（`temperature`、`top_p`、`stop`、`seed`、`reasoning_effort`）：沒有任何可用 offering 能承載時回 422 `unsupported_capability`，且不預留款項，不會默默忽略。目前 OpenAI Responses 承載 `temperature`、`top_p`、`reasoning_effort`（沒有 `stop` 與 `seed`）；Anthropic Messages 承載 `temperature`、`top_p`、`stop`；Gemini（Rust、Go）承載 `temperature`、`top_p`、`stop`；`seed` 與 Anthropic／Gemini 的 `reasoning_effort` 尚無 provider 承載。以上都只用固定的測試資料（fixtures）驗證，未對真實上游驗證。`tags` 目前只會被驗證並納入冪等摘要，尚未寫入請求紀錄或用於限額；它們是給 Observer（尚未提供）與日後的歸因查詢用的。

提示快取（`conformance/contracts.v1.json`、`conformance/tools.v1.json`）：請求可帶 `cache: {"mode": "auto" | "none"}`（不接受其他欄位，沒有 `ttl`）。這是提示，不是 capability：`auto` 只對有明確開關的 provider 生效，目前只有 Anthropic Messages，它會在上游請求頂層加 `cache_control: {"type": "ephemeral"}`（5 分鐘；依 Anthropic 官方文件，快取至最後一個可快取區塊，首次寫入為輸入價的 1.25 倍、讀取為 0.1 倍）；OpenAI 與 Gemini 本來就自動快取，不送任何東西。省略 `cache` 或 `none` 時完全不送，**預設為關閉**，因此沒有人會在不知情下付寫入費；這個預設值（開或關）是 owner 的決定，改它不需要改契約。計費沿用既有的 `cache_write` 與 `cached` meter（預留上限本來就取輸入、快取讀取、快取寫入三者的最高費率，所以預留夠用）。**不含** 1 小時快取（它需要第五個 meter，會動 `Meters`、`charge()` 與 `pricing.v1.json`，等 owner 決定）。自動快取在 Amazon Bedrock 上會被上游以 400 拒絕，所以只適用 Anthropic 自家 API。以上同樣只用固定的測試資料驗證，未對真實上游驗證。

輸出與逾時上限：`limits.max_output_tokens`、offering 與 Service 的 `max_output_tokens` 上限為 1,000,000（原為 8192，後改 131072）；Service 與 offering 的 `max_output_tokens` 可省略，省略表示沒有自己的上限，沒帶 `limits.max_output_tokens` 的呼叫會拿到「Service 上限與各啟用 offering 中最大者」的較小值（offering 沒設上限時以 65,536 計），所以不會因為上限被擋；`limits.timeout_ms` 上限為 600000（原為 120000，超過兩分鐘的推理串流會被切斷）。實際生效的仍是 Service 與 offering 自己設定的值，這只是契約的天花板。

### 3.1.1 推理強度 `reasoning`

Invocation 可帶選填 `"reasoning": {"effort": "minimal" | "low" | "medium" | "high" | "xhigh"}`（strict object）。未知 effort、多餘欄位、`null` 皆回 400 `invalid_request`。省略時行為完全不變：router 不注入預設值，adapter 也不送任何推理欄位，canonical JSON 與冪等摘要不變。四個資料平面（TypeScript、Go、Rust、Python）行為相同。

它與 3.1 的頂層 `reasoning_effort`（`low`、`medium`、`high`，provider 的 capability）並存，兩者互斥：同時帶兩個回 400 `invalid_request`。`reasoning_effort` 行為不變（只有宣告該 capability 的 provider 承載，目前是 OpenAI Responses）；`reasoning.effort` 由 offering 資料決定可用等級，Anthropic 也能承載。兩者在 OpenAI 寫到同一個 `reasoning.effort` 欄位。

哪些 effort 可用是 offering 上的資料，不是程式裡的模型名稱判斷。Offering 可帶選填 `reasoning`：

```json
"reasoning": {"levels": ["low", "medium", "high"], "default": "medium", "wire": "openai.reasoning.effort"}
```

- `levels`：非空、不重複的 effort 陣列；`default`（選填）必須在 `levels` 內，只是記錄上游未指定時的預設，router 不會代送。
- `wire`：adapter 寫入 effort 的位置，`openai.reasoning.effort`（OpenAI Responses `reasoning.effort`）、`anthropic.output_config.effort`（Anthropic Messages：`thinking: {"type": "adaptive"}` 加 `output_config.effort`，不送 `budget_tokens`；與 structured output 的 `output_config.format` 合併在同一個 `output_config`，與 `cache_control` 並存）、`openai_chat.reasoning_effort`、`gemini.thinking_level`（Gemini generateContent：`generationConfig.thinkingConfig.thinkingLevel`，值為原樣的 effort，不依模型換算、不送 `thinkingBudget`；與 structured output 的 `responseMimeType`／`responseJsonSchema` 及 sampling 欄位合併在同一個 `generationConfig`。由 Rust、Go 的 Gemini provider 服務；TypeScript 與 Python 沒有 Gemini provider）。`openai_chat.reasoning_effort` 目前沒有 adapter 服務，帶 effort 路由到它會回 422。

Routing：帶 `reasoning` 時，沒有 `reasoning` capability 或 `levels` 不含該 effort 的 offering 以 `reasoning_unsupported` 排除（順序在 `output_limit` 之後、`meter_limit` 與 `budget_exceeded` 之前；Rust、Go 的 `structured_output_unsupported` 排在它之後）。沒有候選且有任一 offering 因 `reasoning_unsupported` 被排除時回 422 `unsupported_capability`，`message` 寫出被拒的 effort；不做最近等級的對應。

Anthropic 開啟 thinking 時限制 sampling：`temperature` 不可送（任何值），`top_p` 只能在 0.95 到 1 之間（`top_k` 也不可送，本契約沒有 `top_k`）。Anthropic adapter 只在帶 `reasoning` 時送 thinking，所以這個檢查只在帶 `reasoning` 時生效：`wire` 為 `anthropic.output_config.effort` 的 offering，若請求帶 `sampling.temperature` 或小於 0.95 的 `sampling.top_p`，以 `reasoning_sampling_conflict` 排除（在 `reasoning_unsupported` 與 `parameter_rejected` 之後），其他 wire 的 offering 照常可以服務這個請求。依 wire 判斷，不看模型名稱。沒有候選且有任一 offering 因 `reasoning_sampling_conflict` 被排除時回 422 `unsupported_capability`（這是只在 thinking 開啟時才有的限制，所以歸在 capability），`message` 寫出參數與 effort，例如 `sampling parameter "temperature" is not supported with reasoning effort "high" by any eligible offering of this service`，或 `sampling parameter "top_p" below 0.95 ...`；兩者都有時寫 `temperature`。這個 message 優先於 `reasoning_unsupported` 的 message。較新的 Claude 模型不論是否開啟 thinking 都拒絕非預設的 sampling，這屬於個別模型的限制，由 offering 的 `rejects` 資料表達（見下段）；沒有寫 `rejects` 的 offering 仍由上游以 400 拒絕。依據：<https://platform.claude.com/docs/en/build-with-claude/thinking>（Limits and feature compatibility，Sampling parameters）。

Anthropic 開啟 thinking 時也不接受強制呼叫工具：`tool_choice` 為 `"required"`（對應 Anthropic 的 `any`）或指名某個工具時，上游回 400，只有 `auto` 與 `none` 可以。因為 Anthropic adapter 在帶 `reasoning` 時一律送 `thinking: {type: "adaptive"}`，所以 `wire` 為 `anthropic.output_config.effort` 的 offering，在請求帶 `reasoning` 且強制呼叫工具時，以 `reasoning_tool_choice_conflict` 排除（順序在 `reasoning_sampling_conflict` 之後；其他 wire 的 offering 照常可以服務這個請求，沒有 `reasoning` 時也不受影響）。依 wire 判斷，不看模型名稱。沒有候選且有任一 offering 因 `reasoning_tool_choice_conflict` 被排除時回 422 `unsupported_capability`，`message` 為 `a forced tool choice is not supported with reasoning effort "<effort>" by any eligible offering of this service`；優先於 `reasoning_unsupported` 的 message，但在 `reasoning_sampling_conflict` 的 message 之後（同一請求兩者都衝突時，先排除的是 sampling）。Python 後端拒絕 tools（見各後端差異），所以只有路由函式帶這條規則，請求在解析階段就回 400。依據：<https://platform.claude.com/docs/en/build-with-claude/extended-thinking>（Feature compatibility）。

Offering 可帶選填 `rejects`：該模型一律拒絕的 sampling 控制項，取值 `temperature`、`top_p`（本契約可承載、且模型可能拒絕的 sampling 控制項），不重複，空陣列表示不拒絕任何項目；未知值、重複、`null` 或非陣列回 400 `invalid_request`。這是 offering 上的資料，不由模型名稱推斷，與 Super Router Cloud 的 `rejects` 同名同義。請求設定了 offering `rejects` 中的任一控制項（不論值為何、不論是否帶 `reasoning`）時，該 offering 以 `parameter_rejected` 排除，順序在 `reasoning_unsupported` 之後、`reasoning_sampling_conflict` 之前（Rust、Go 的 `structured_output_unsupported` 排在它們之後）。沒有候選且有任一 offering 因 `parameter_rejected` 被排除時回 422 `unsupported_parameter`，`details` 為 `{"parameter": "<名稱>"}`（依排除順序第一個這樣的 offering，取它 `rejects` 中依序第一個被請求設定的控制項），`message` 例如 `sampling parameter "temperature" is not accepted by any eligible offering of this service`。`unsupported_parameter` 優先於所有 `unsupported_capability`（`reasoning_sampling_conflict`、`reasoning_tool_choice_conflict`、`reasoning_unsupported`）：被拒的 offering 已通過前面所有檢查（包含 effort），擋住請求的是這個控制項。路由器不會刪掉或改寫該控制項。`GET /v1/services` 不列出 `rejects`。

通過 provider capability 篩選（`capability_unsupported`）的候選中，若有任一個所屬 provider adapter 不服務該 offering 的 `wire`，也在預留前回 422 `unsupported_capability`（這是設定錯誤，Rust、Go 即使該 offering 正在健康冷卻中也照樣拒絕）。

`GET /v1/services` 的每個 service 帶 `reasoning: {"levels": [...]}`：所有啟用 offering 都接受的 effort 交集，依 effort 由低到高排列。只要有一個啟用 offering 沒有 `reasoning` capability、沒有啟用 offering，或交集為空，就省略此欄位，因為這時有些 effort 會被部分 offering 拒絕。

### 3.2 成功回應

```json
{
  "id": "req_demo",
  "execution_status": "succeeded",
  "billing_status": "settled",
  "service_version": 1,
  "model": "model_demo_v1",
  "tier": "chat/low",
  "output": {"role": "assistant", "content": "可以先建立一個 Service。"},
  "usage": {
    "status": "confirmed",
    "meters": {"input_uncached_tokens": 20, "input_cached_tokens": 0, "output_tokens": 18}
  },
  "billing": {
    "customer_charge": {"asset": "credit:workspace-demo", "atoms": "38000000", "scale": 9}
  }
}
```

上例價格為虛構範例，不代表正式售價。Usage 僅描述交付的 billable result；管理 trace 可看到所有失敗 Attempt 的 usage 與供應成本。沒有 customer_sale 時 `customer_charge` 為 null；待對帳時也為 null 並標示 pending，不能用零代表未知。平台費及供應成本僅對具權限的開發者／operator 顯示。

### 3.3 SSE

在驗證與預留成功後才送出 HTTP 200 `text/event-stream`。每個 event 有遞增 sequence 及 request ID；順序為：

```text
event: request.started
data: {"request_id":"req_demo","sequence":1,"service_version":1}

event: output.delta
data: {"request_id":"req_demo","sequence":2,"text":"你好"}

event: request.completed
data: {"request_id":"req_demo","sequence":3,"execution_status":"succeeded","billing_status":"pending"}
```

Terminal event 為 `request.completed` 或 `request.failed`，最多一個；連線遺失可能完全收不到 terminal，客戶端必須 GET 狀態。HTTP headers 送出後錯誤使用 SSE event，不假裝能改 HTTP status。首個 output delta 後禁止透明 fallback。連線斷開預設觸發取消意圖；上游取消不確定時進 unknown／pending。SSE completed 可以 billing pending，最終帳務由 GET 或 webhook 得知。

客戶端保持連線但停止讀取時，一次寫入超過 30 秒仍未被取走，伺服器會中斷連線並取消上游呼叫（結果與連線遺失相同：請求停在 `unknown` 或 `partial`，預留額度保留給 reconciliation）。TypeScript、Go、Python 的伺服器都有這個上限（`streamStallMs`、`StreamStall`、`stream_stall`）；Rust 不會被卡住，它把事件排進佇列，上游照常跑完。

## 4. 管理 API

下表集合路徑均在 `/v1/admin` 下；GET detail 採 `/{id}`、列表按共通分頁。POST create 回 201，明確 action 回 200 或處理中 202。

下表是各階段的設計範圍，不是目前已實作的路徑清單。已實作的管理路徑與形狀以 [`docs/generated/openapi.json`](generated/openapi.json) 為準（例如發布版本是 `POST /v1/admin/service-versions`，不是下表的 `/services/{id}/versions`）。

| 資源／動作 | Methods | Scope / 階段 |
| --- | --- | --- |
| `/services`、`/services/{id}/versions` | GET、POST | service:write；P1 |
| `/service-versions/{id}` | GET、PATCH draft | service:write；P1 |
| `/service-versions/{id}/publish` | POST，固定關聯版本並切換 active pointer | service:write；P1 |
| `/services/{id}/disable` | POST | service:write；P1 |
| `/model-groups`、`/model-groups/{id}/versions` | GET、POST | routing:write；P1 |
| `/routing-policies`、`/routing-policies/{id}/versions` | GET、POST | routing:write；P1 |
| `/routing/dry-run` | POST，不呼叫上游 | routing:write；P1 |
| `/connections` | GET、POST | connection:write；self-host only |
| `/connections/{id}/rotate`、`/connections/{id}/disable` | POST | connection:write；self-host only |
| `/prices`、`/prices/{id}/versions` | GET、POST | billing:write；P1 |
| `/customers` | GET、POST | billing:write；P1 |
| `/accounts/{id}/balance`、`/accounts/{id}/entries` | GET | billing:read；P1 |
| `/accounts/{id}/adjustments` | POST，reason 必填 | billing:write；P1 |
| `/settlements/{id}/refunds` | POST，金額不得超過尚未退款額 | billing:write；P2 |
| `/plans`、`/plans/{id}/versions` | GET、POST | billing:write；P2 |
| `/subscriptions`、`/subscriptions/{id}/cancel` | POST | billing:write；P2 |
| `/subscriptions/{id}` | GET | billing:read；P2 |
| `/payment-orders` | POST | billing:write；P2 |
| `/requests/{id}/trace`、`/health`、`/audit-events` | GET | operations:read；P1 基礎、P2 完整 |
| `/reports/usage`、`/reports/costs`、`/reconciliation-cases` | GET | 對應 operations／billing read；P2 |
| `/reconciliation-cases/{id}/resolve` | POST，證據、處理方式與 reason | billing:write；P2 |
| `/webhook-endpoints` | GET、POST | workspace admin；P2 |

平台 connection 管理由隔離的 `/v1/platform/connections` 與 `platform:operate` 控制；不能讓 Cloud workspace manager 使用 self-host 路徑建立供應來源。

### 4.1 發布 Service version 範例

先建立 Service 與 draft version，再呼叫 publish；publish body 只帶 expected revision。以下為 draft 內容：

```json
{
  "selection": {"mode": "tier", "group_version_id": "gv_chat_low_1"},
  "routing_policy_version_id": "rp_balanced_1",
  "price_version_id": "price_chat_1",
  "contract": {
    "input_kind": "chat_text",
    "output_kind": "chat_text",
    "max_output_tokens": 2048,
    "partial_output_billing": "confirmed_usage",
    "unknown_usage_policy": "reconcile_then_resolve"
  }
}
```

Publish 需驗證同租戶 references、能力、價格 asset、有限預算與規則完整性；不符回 422，不能發布後等第一次呼叫才發現沒有合法設定。

### 4.2 Routing dry-run

輸入為 Service/version、需求能力、估計 input/output tokens；回傳 `snapshot_at`、`selected_offering`、`eligible`、`excluded`、每個候選的原因碼、正規化分數與估計成本。僅供管理員；不預留、不保證後續可用、不洩漏其他租戶的 offering。

### 4.3 調整與退款

調整請求包含 account、asset、signed amount、reason 及 external reference；權限限定帳戶 owner。退款引用原 settlement 與部分／全部 atoms，按原 bucket allocations 還原。支付渠道的現金退款另有 payment order 流程；回補 credits 不等於信用卡退款成功。

## 5. 錯誤契約

```json
{
  "error": {
    "code": "no_eligible_offering",
    "message": "No offering of the Service can take this call.",
    "hint": "Run POST /v1/admin/routing/dry-run to see why each offering was excluded.",
    "retryable": false,
    "request_id": "req_demo",
    "details": {"reason_codes": ["region_mismatch"]}
  }
}
```

| HTTP | Code 範例 | 行為 |
| --- | --- | --- |
| 400 | invalid_request、missing_idempotency_key | 修正請求 |
| 401 | invalid_key | 不重試原憑證；過期、撤銷、成員已停用的 key 都回這個碼 |
| 403 | scope_denied、byok_not_allowed | 不以換 payer 繞過 |
| 404 | resource_not_found | 跨租戶物件亦回 404，避免枚舉 |
| 402 | insufficient_balance、budget_exceeded | 不發送上游；不自動換帳戶 |
| 409 | idempotency_conflict、state_conflict | 查詢既有資源 |
| 422 | unsupported_capability、unsupported_parameter、no_eligible_offering | 修改能力／政策或拿掉被拒的參數，不盲目重試 |
| 429 | window_limit_reached | 訂閱的時段或每週額度用完；`details.resets_at` 是重置時間，`retryable` 說明等到重置是否有用；相同邏輯請求保持 key |
| 429 | rate_limited | 只有 Rust 伺服器開了每個來源位址的請求上限時出現；照 `Retry-After` 秒數再試 |
| 502 | upstream_failed | 是否可重試由確定執行狀態決定 |
| 503 | provider_unavailable、execution_unknown | `provider_unavailable`：沒有可用的供應轉接器；`execution_unknown`：結果不確定；兩者都保持 key，回應附 request ID 時先查 request 狀態，可能仍 pending |

每個錯誤都有 `message`（發生什麼事）與 `hint`（下一步怎麼做），文字依 `code` 定義在 `conformance/errors.v1.json`（改完跑 `node scripts/export-errors.mjs`，四個後端用同一份）；`unsupported_capability` 與 `unsupported_parameter` 的 `message` 可能寫出被拒的具體項目。`details` 只在有結構化事實時出現（目前為 `window_limit_reached` 與 `unsupported_parameter` 的 `parameter`）。固定政策無候選回 422；暫時全部供應不可用回 503。Unknown 結果須附已有 request ID，不能因 HTTP 5xx 就認定未執行。

## 6. 付款 ingress 與事件

付款入口：`POST /v1/integrations/payments/{integration_id}/events`。依 adapter 驗證原始 body 簽章、時效與商戶上下文；不可把任意 caller 提交的 `paid:true` 當付款證據。原子寫 payment inbox 後回 202；處理失敗由 worker 重試。外部 event ID 與 order/period business key 分別去重。

對外事件至少一次投遞、不保證跨 aggregate 順序；接收端依 event ID 去重，依 aggregate revision 判斷順序，需要時 GET 最新狀態。

```json
{
  "id": "evt_demo",
  "type": "billing.settled",
  "schema_version": 1,
  "occurred_at": "2026-11-04T15:00:00Z",
  "workspace_id": "ws_demo",
  "environment_id": "env_test",
  "aggregate": {"type": "request", "id": "req_demo", "revision": 4},
  "data": {"request_id": "req_demo", "billing_status": "settled"}
}
```

事件種類：`request.completed`、`request.failed`、`billing.settled`、`billing.released`、`billing.corrected`、`subscription.updated`、`entitlement.granted`、`reconciliation.required`。不在事件放 prompt、completion 或 secrets。

Webhook 簽章提案：HMAC-SHA256(secret, timestamp + `.` + raw_body)，header 傳 timestamp、key ID、signature；接收端驗證 5 分鐘窗口並保留 event 去重。每次重送更新簽章 timestamp，event ID 不變。輪替期間接受明確列出的新舊 key IDs。

投遞收到 2xx 即確認；網路錯誤／非 2xx 以指數退避加 jitter 重送，最多 24 小時後 dead-letter；禁止跟隨到未驗證 URL 的 redirect，且設定 egress 限制。24 小時是提案預設，可版本化調整；管理員可重送同 event，不新建業務扣款。

## 7. 後續 API

P3：Task 定義／版本、建立 run、查詢、取消及 task events；需要先固定成功契約，不能只為現有推論換名稱。

P4：App 註冊、使用者授權／撤銷、grant 限額與 User pays。協定、token 類型與 consent UX 另立身份安全設計；P1/P2 對這些能力回 unsupported，不提供假授權入口。
