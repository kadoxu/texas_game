from pathlib import Path

from pydantic import Field, SecretStr
from pydantic_settings import BaseSettings, SettingsConfigDict

# 集中读取并校验客服服务配置。
class Settings(BaseSettings):
    model_config = SettingsConfigDict(                                  # 指定环境变量与配置文件的读取方式。
        env_prefix="SUPPORT_",                                          # 环境变量统一以 SUPPORT_ 开头。
        env_file=Path(__file__).resolve().parent / ".env",              # 固定读取当前文件旁的配置。
        env_file_encoding="utf-8",                                      # 支持中文路径与 UTF-8 文件。
        extra="ignore",                                                 # 忽略配置文件中不属于当前服务的其他字段。
    )
    deepseek_api_key: SecretStr | None = None                           # 密钥使用受保护类型，默认不输出原文。
    deepseek_base_url: str = "https://api.deepseek.com"                 # DeepSeek 官方接口地址。
    deepseek_model: str = Field(default="deepseek-flash", min_length=1)  # 使用账户可用模型。
    llm_max_tokens: int = Field(default=1024, ge=128, le=4096)           # 为正文与来源标记留出预算，输出仍须通过1000字符校验。
