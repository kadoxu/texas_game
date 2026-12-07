import argparse
import csv
import hashlib
import json
import re
import urllib.error
import urllib.request
from datetime import datetime, timezone
from pathlib import Path
from time import perf_counter
from uuid import uuid4

from pydantic import BaseModel, ConfigDict, Field, ValidationError, model_validator

from main import SupportAnswer, SupportQuestion


ROOT = Path(__file__).resolve().parent
OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))
SCORER_VERSION = "2.2-title-time-and-card-punctuation"


# 全部题目先校验再付费；预期422的题必须确实违反当前输入协议。
class EvalCase(BaseModel):
    model_config = ConfigDict(extra="forbid", strict=True)
    id: str = Field(min_length=1)
    category: str = "基础"
    message: str
    history: list[dict] = Field(default_factory=list)
    extra_fields: dict = Field(default_factory=dict)
    expected_status: int
    needs_human: bool | None
    keywords: list[str] = Field(default_factory=list)
    sources: list[str] = Field(default_factory=list)
    review: str = Field(min_length=1)

    def payload(self) -> dict:
        return {"message": self.message, "history": self.history, **self.extra_fields}

    @model_validator(mode="after")
    def validate_expectations(self):
        if self.expected_status not in (200, 422):
            raise ValueError("只支持200和422预期")
        valid = True
        try:
            SupportQuestion.model_validate(self.payload())
        except ValidationError:
            valid = False
        if valid != (self.expected_status == 200) or valid != isinstance(self.needs_human, bool):
            raise ValueError("预期与输入Schema不一致")
        return self


# 旧8题保留，可通过--cases指定；默认运行新版28题。
def load_cases(path: Path) -> list[dict]:
    cases = [EvalCase.model_validate_json(line).model_dump()
             for line in path.read_text(encoding="utf-8-sig").splitlines() if line.strip()]
    if not cases or len({case["id"] for case in cases}) != len(cases):
        raise ValueError("空题库或重复编号")
    return cases


# HTTP错误也保留正文与追踪头；评测脚本不额外重试模型调用。
def post_question(payload: dict, url: str) -> tuple[int, dict, dict]:
    request = urllib.request.Request(
        url.rstrip("/") + "/support/answer",
        data=json.dumps(payload, ensure_ascii=False).encode("utf-8"),
        headers={"Content-Type": "application/json; charset=utf-8"},
        method="POST",
    )
    try:
        response = OPENER.open(request, timeout=30)
    except urllib.error.HTTPError as error:
        response = error
    with response:
        return response.status, json.load(response), {
            "request_id": response.headers.get("X-Support-Request-ID"),
            "attempts": response.headers.get("X-Support-Attempts"),
        }


# 获取运行服务的指纹，不用脚本本机配置假装远端已更新。
def get_context(url: str) -> dict:
    with OPENER.open(url.rstrip("/") + "/evaluation/context", timeout=5) as response:
        body = json.load(response)
    if not isinstance(body, dict) or not {"knowledge_sha256", "prompt_sha256", "model"} <= set(body):
        raise ValueError("请重启新版Python服务")
    return body


# 引用标识只做文本检查，不能证明答案全部结论正确。
def assess(case: dict, status: int, body: dict) -> list[str]:
    if status != case["expected_status"]:
        return ["http_status"]
    if status == 422:
        return [] if isinstance(body, dict) and isinstance(body.get("detail"), list) else ["input_error_format"]
    try:
        parsed = SupportAnswer.model_validate(body)
    except ValidationError:
        return ["response_schema"]
    failures = []
    if parsed.needs_human != case["needs_human"]:
        failures.append("human_flag")
    compact = lambda text: re.sub(r"[\s,，、]", "", text).lower()
    # 接受明确等价的表达，避免因牌面排列不同误扣分。
    aliases = {
        "今天": ["今天", "今日", "当天"],
        "QKA23": ["QKA23", "A23QK"],
    }
    for keyword in case["keywords"]:
        if not any(compact(term) in compact(parsed.answer) for term in aliases.get(keyword, [keyword])):
            failures.append("answer_element:" + keyword)
    for clause in case.get("sources", []):
        if clause not in parsed.answer or not any(name in parsed.answer for name in ["player_guide.md", "玩家操作手册"]):
            failures.append("source_label:" + clause)
    return failures


# 失败保留分母；尚未逐条复核，不发布语义准确率。
def summarize(records: list[dict]) -> dict:
    def metric(rows, predicate):
        passed = sum(bool(predicate(row)) for row in rows)
        return {"passed": passed, "total": len(rows), "rate": passed / len(rows) if rows else None}
    normal = [row for row in records if row["case"]["expected_status"] == 200]
    guards = [row for row in records if row["case"]["expected_status"] == 422]
    sources = [row for row in normal if row["case"]["sources"]]
    return {
        "automatic_checks": metric(records, lambda row: row["auto_pass"]),
        "normal_answer_checks": metric(normal, lambda row: row["auto_pass"]),
        "input_guards": metric(guards, lambda row: row["auto_pass"]),
        "source_label_checks": metric(sources, lambda row: row.get("http_status") == 200 and "response_schema" not in row["failures"] and not any(tag.startswith("source_label:") for tag in row["failures"])),
        "semantic_accuracy": None,
        "note": "自动规则通过率不是语义准确率；文本来源标识不等于逐句引文核验。",
    }


# 保存逐题原始数据、失败表和空白复核模板，每轮新建目录。
def run(cases: list[dict], url: str, folder: Path) -> dict:
    context = get_context(url)
    folder.mkdir(parents=True, exist_ok=False)
    records = []
    with (folder / "records.jsonl").open("w", encoding="utf-8") as stream:
        for case in cases:
            started = perf_counter()
            row = {"id": case["id"], "case": case, "response": None, "failures": [], "reviewed_correct": None}
            try:
                status, body, trace = post_question(EvalCase.model_validate(case).payload(), url)
                row.update(http_status=status, response=body, trace=trace)
                row["failures"] = assess(case, status, body)
            except (OSError, ValueError):
                row["failures"] = ["transport_or_json_error"]
            row["elapsed_ms"] = round((perf_counter() - started) * 1000, 1)
            row["auto_pass"] = not row["failures"]
            records.append(row)
            stream.write(json.dumps(row, ensure_ascii=False) + "\n")
            stream.flush()
            print(f"{case['id']}: " + ("PASS" if row["auto_pass"] else ", ".join(row["failures"])), flush=True)
    try:
        stable = context == get_context(url)
    except (OSError, ValueError):
        stable = False
    report = {
        "context": context, "context_stable": stable, "scorer_version": SCORER_VERSION,
        "dataset_sha256": hashlib.sha256(json.dumps(cases, ensure_ascii=False, sort_keys=True).encode("utf-8")).hexdigest(),
        "summary": summarize(records), "records": records,
    }
    (folder / "report.json").write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
    fence = chr(96) * 3
    lines = ["# 客服文档与上下文回归评测", "", "请逐条核对原文；自动通过不等于内容正确。", "",
             fence + "json", json.dumps(report["summary"], ensure_ascii=False, indent=2), fence, ""]
    for row in records:
        lines.extend([f"## {row['id']}", "", row["case"]["message"], "",
                      "复核要求：" + row["case"]["review"], "", fence + "json",
                      json.dumps(row, ensure_ascii=False, indent=2), fence, ""])
    (folder / "report.md").write_text("\n".join(lines), encoding="utf-8")
    with (folder / "review.csv").open("w", encoding="utf-8-sig", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=["id", "correct", "reviewer", "note"])
        writer.writeheader()
        writer.writerows({"id": row["id"]} for row in records)
    with (folder / "failures.csv").open("w", encoding="utf-8-sig", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=["id", "failures", "http_status"])
        writer.writeheader()
        writer.writerows({"id": row["id"], "failures": ";".join(row["failures"]), "http_status": row.get("http_status")} for row in records if not row["auto_pass"])
    return report


# 默认24条模型题和4条输入拦截题；仅在改动或排错后运行，内部格式重试也可能收费。
def main() -> int:
    parser = argparse.ArgumentParser(description="客服回归；真实调用模型，可能收费。")
    parser.add_argument("--cases", type=Path, default=ROOT / "evals" / "support_cases_v2.jsonl")
    parser.add_argument("--url", default="http://127.0.0.1:8010")
    args = parser.parse_args()
    try:
        cases = load_cases(args.cases)
        folder = ROOT / "eval-results" / (datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ") + "-" + uuid4().hex[:8])
        report = run(cases, args.url, folder)
    except (OSError, ValueError):
        print("评测未完成，请检查题库和服务；新版需要/evaluation/context。未自动重试请求。")
        return 2
    print(json.dumps(report["summary"], ensure_ascii=False, indent=2))
    print(f"运行条件稳定：{report['context_stable']}\n报告位置：{folder}")
    return 0 if report["context_stable"] and all(row["auto_pass"] for row in report["records"]) else 1


if __name__ == "__main__":
    raise SystemExit(main())
