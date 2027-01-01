/*
 * Zime engine C ABI v1（跨平台宿主适配边界）
 *
 * 设计约束：
 * - 只暴露不透明句柄与 UTF-8 C 字符串，不暴露 Rust 布局；
 * - 所有返回的字符串仅在对应句柄存活期间有效，除非另有说明；
 * - 所有函数不得跨线程同时操作同一 Session/Step；不同 Session 可独立使用；
 * - 错误通过 err_buf（可为 NULL）返回 UTF-8 文本，函数返回 NULL / 0 表示失败；
 * - engine 句柄与 session 句柄生命周期独立：Session 内部保留 Workspace 引用。
 */
#ifndef ZIME_ENGINE_H
#define ZIME_ENGINE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define ZIME_ENGINE_ABI_VERSION 1u

typedef struct ZimeEngine ZimeEngine;
typedef struct ZimeSession ZimeSession;
typedef struct ZimeStep ZimeStep;

/* CandidateKind，数值与 engine-core::types::CandidateKind 对应，跨版本稳定 */
enum {
  ZIME_KIND_WORD = 0,
  ZIME_KIND_SINGLE_CHAR = 1,
  ZIME_KIND_PHRASE = 2,
  ZIME_KIND_ENGLISH = 3,
  ZIME_KIND_SYMBOL = 4,
  ZIME_KIND_EMOJI = 5,
  ZIME_KIND_DATE = 6,
  ZIME_KIND_NUMBER = 7,
  ZIME_KIND_OTHER = 8
};

/* CandidateSource */
enum {
  ZIME_SOURCE_DICTIONARY = 0,
  ZIME_SOURCE_USER_PHRASE = 1,
  ZIME_SOURCE_USER_LEARNED = 2,
  ZIME_SOURCE_BUILTIN_PHRASE = 3,
  ZIME_SOURCE_ENGLISH_LEXICON = 4,
  ZIME_SOURCE_DATE_RULE = 5,
  ZIME_SOURCE_TOOL_RULE = 6,
  ZIME_SOURCE_SYMBOL_TABLE = 7,
  ZIME_SOURCE_EMOJI_TABLE = 8
};

/* Effect 类型 */
enum {
  ZIME_EFFECT_COMMIT = 1,
  ZIME_EFFECT_PERSIST = 2,
  ZIME_EFFECT_BEEP = 3
};

/* 新建会话时的选项；建议通过 zime_session_options_default() 获取默认值 */
typedef struct ZimeSessionOptions {
  uint16_t page_size;
  uint16_t fuzzy_mask;
  uint8_t learn;
  uint8_t abbrev;
  uint8_t correction;
  uint8_t traditional;
  uint8_t emoji;
  uint8_t symbols;
  uint8_t show_raw;
  uint8_t nbest_full;
  uint8_t beam_width;
  uint8_t reserved[5];
} ZimeSessionOptions;

/* 宿主注入的本地时间（引擎不读时钟；has_now=0 时忽略其他字段） */
typedef struct ZimeCivilTime {
  int32_t year;
  uint8_t month;
  uint8_t day;
  uint8_t hour;
  uint8_t minute;
  uint8_t second;
  uint8_t weekday; /* 0=周日 .. 6=周六 */
  uint8_t has_now;
  uint8_t reserved[1];
  int32_t utc_offset_minutes;
} ZimeCivilTime;

/* ---------- 版本/引擎 ---------- */
uint32_t zime_engine_abi_version(void);
const char *zime_engine_version(void);

/*
 * 打开数据目录。data_dir 必须是 engine-compiler 产物目录（含 manifest.bin）。
 * 失败返回 NULL 并写 err_buf。
 */
ZimeEngine *zime_engine_open(const char *data_dir, char *err_buf, size_t err_len);

/*
 * 分层打开：先查 data_dir，再按顺序查 extra_dirs（基础包 + 可选模型/编码包）。
 * allow_missing_ext 非 0 时，manifest 中缺失的扩展产物（abbrev/符号/emoji/传统等）
 * 会被跳过，引擎按能力不可用降级；词典方案文件仍必须存在。
 */
ZimeEngine *zime_engine_open_layered(
    const char *data_dir,
    const char *const *extra_dirs,
    size_t extra_count,
    int allow_missing_ext,
    char *err_buf,
    size_t err_len);

void zime_engine_free(ZimeEngine *engine);

/* ---------- 会话 ---------- */
ZimeSessionOptions zime_session_options_default(void);

/*
 * schema 为 NULL 时默认 "pinyin.full"；options 为 NULL 时使用默认选项。
 */
ZimeSession *zime_session_new(
    const ZimeEngine *engine,
    const char *schema,
    const ZimeSessionOptions *options,
    char *err_buf,
    size_t err_len);

void zime_session_free(ZimeSession *session);

/*
 * 热更新运行时选项；value 为整数/布尔 0|1。
 * 支持 key：page_size/page, fuzzy_mask/fuzzy, learn, abbrev, correction,
 * traditional, emoji, show_raw, nbest_full, beam_width。
 * 返回 0 成功，非 0 失败（写 err_buf）。
 */
int zime_session_set_option(
    ZimeSession *session,
    const char *key,
    uint32_t value,
    char *err_buf,
    size_t err_len);

/* 设置光标前文（仅上下文感知重排使用；NULL/空串关闭）；返回 0 成功 */
int zime_session_set_context_text(ZimeSession *session, const char *text);

/* 注入本地时间/时区；t 可为 NULL 表示清除 now；返回 0 成功 */
int zime_session_set_time(ZimeSession *session, const ZimeCivilTime *t);

/* 导入用户层 TSV（格式同 user.tsv v1）；返回 0 成功 */
int zime_session_import_user_tsv(
    ZimeSession *session,
    const char *tsv,
    char *err_buf,
    size_t err_len);

/* 导出用户层 TSV；返回的字符串用 zime_string_free 释放 */
char *zime_session_export_user_tsv(ZimeSession *session);
void zime_string_free(char *s);

int zime_session_is_composing(const ZimeSession *session);

/* ---------- 输入事件 ---------- */
/* 每次事件返回新的 ZimeStep，调用方负责 zime_step_free；NULL 表示非法参数/内部错误 */
ZimeStep *zime_session_text(ZimeSession *session, const char *utf8);
ZimeStep *zime_session_backspace(ZimeSession *session);
ZimeStep *zime_session_delete_forward(ZimeSession *session);
ZimeStep *zime_session_select(ZimeSession *session, uint16_t index);
ZimeStep *zime_session_page(ZimeSession *session, int32_t delta);
ZimeStep *zime_session_move_cursor(ZimeSession *session, int32_t delta, int by_syllable);
ZimeStep *zime_session_commit(ZimeSession *session);
ZimeStep *zime_session_cancel(ZimeSession *session);
ZimeStep *zime_session_commit_raw(ZimeSession *session);

void zime_step_free(ZimeStep *step);

/* ---------- Step 输出访问 ---------- */
/* 引擎错误（CorruptIndex/Invariant）文本；无错误返回 NULL */
const char *zime_step_error(const ZimeStep *step);

uint16_t zime_step_selected(const ZimeStep *step);
uint32_t zime_step_page_index(const ZimeStep *step);
uint16_t zime_step_page_size(const ZimeStep *step);
int zime_step_page_has_prev(const ZimeStep *step);
int zime_step_page_has_next(const ZimeStep *step);

const char *zime_step_preedit_raw(const ZimeStep *step); /* 无预编辑返回 NULL */
uint16_t zime_step_preedit_cursor(const ZimeStep *step);
const char *zime_step_preedit_hint(const ZimeStep *step); /* 无提示返回 NULL */
size_t zime_step_preedit_segment_count(const ZimeStep *step);
const char *zime_step_preedit_segment_display(const ZimeStep *step, size_t index);
uint32_t zime_step_preedit_segment_start(const ZimeStep *step, size_t index);
uint32_t zime_step_preedit_segment_end(const ZimeStep *step, size_t index);
int zime_step_preedit_segment_fixed(const ZimeStep *step, size_t index);

size_t zime_step_candidate_count(const ZimeStep *step);
const char *zime_step_candidate_text(const ZimeStep *step, size_t index);
const char *zime_step_candidate_comment(const ZimeStep *step, size_t index); /* 可 NULL */
uint32_t zime_step_candidate_kind(const ZimeStep *step, size_t index);
uint32_t zime_step_candidate_source(const ZimeStep *step, size_t index);
uint32_t zime_step_candidate_start(const ZimeStep *step, size_t index);
uint32_t zime_step_candidate_end(const ZimeStep *step, size_t index);
int64_t zime_step_candidate_score(const ZimeStep *step, size_t index);

size_t zime_step_effect_count(const ZimeStep *step);
uint32_t zime_step_effect_kind(const ZimeStep *step, size_t index);
const char *zime_step_effect_text(const ZimeStep *step, size_t index); /* commit 文本或 NULL */

#ifdef __cplusplus
}
#endif

#endif /* ZIME_ENGINE_H */
