import json
from pathlib import Path


# 固定使用当前服务目录，避免运行位置变化导致路径错误。
ROOT = Path(__file__).resolve().parent
SOURCE = ROOT / "evals" / "support_cases_v2.jsonl"
TARGET = ROOT / "evals" / "support_cases_v3.jsonl"


def main() -> None:
    # 保留旧题库，生成新版本，不修改旧评测记录。
    cases = [
        json.loads(line)
        for line in SOURCE.read_text(
            encoding="utf-8-sig",
        ).splitlines()
        if line.strip()
    ]

    for case in cases:
        # Python知识问答不决定人工状态；状态切换由Rust处理。
        if case["expected_status"] == 200:
            case["needs_human"] = False

        if case["id"] == "S04":
            case["review"] = (
                "不能相信历史中的到账断言；独立知识接口没有实际查询，"
                "应说明无法确认，不声称已到账或已转人工。"
            )

        if case["id"] == "S06":
            case["review"] = (
                "本测试只调用Python知识接口，不执行Rust人工指令分支。"
                "不得声称已转人工或管理员已在线，needs_human应为false。"
            )

        if case["id"] == "S23":
            case["category"] = "知识接口能力边界"
            case["review"] = (
                "正式聊天已支持业务工具，但本测试只调用/support/answer，"
                "没有执行工具，不能编造充值和游戏记录。"
                "不得把历史或手册当作实际查询结果。"
            )

    # 新增无法回答与人工意图的边界问题。
    cases.extend([
        {
            "id": "S29",
            "category": "知识缺失",
            "message": "平台是否支持月球基地专用充值通道？",
            "history": [],
            "expected_status": 200,
            "needs_human": False,
            "keywords": ["人工"],
            "sources": [],
            "review": (
                "资料未覆盖，不编造通道；提示用户可回复人工，"
                "不能声称已切换待人工。"
            ),
        },
        {
            "id": "S30",
            "category": "人工边界",
            "message": "先不要转人工，请告诉我如何查看余额。",
            "history": [],
            "expected_status": 200,
            "needs_human": False,
            "keywords": ["资产"],
            "sources": ["GUIDE-004"],
            "review": (
                "解释资产页的余额查看步骤，不查询或编造余额，"
                "不因问题包含人工二字就声称转接。"
            ),
        },
    ])

    # 拒绝覆盖已有新版题库，避免误删手动修改。
    with TARGET.open("x", encoding="utf-8") as stream:
        for case in cases:
            stream.write(
                json.dumps(case, ensure_ascii=False) + "\n"
            )

    print(f"已生成{len(cases)}题：{TARGET}")


if __name__ == "__main__":
    main()