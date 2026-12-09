#include <libqalculate/BuiltinFunctions.h>
#include <libqalculate/Calculator.h>
#include <libqalculate/util.h>
#include <cstring>
#include <memory>
#include <mutex>

static std::mutex mutex;
static std::unique_ptr<Calculator> engine;

extern "C" size_t kaze_evaluate(const char* input, char* output, size_t capacity, int user_data) noexcept {
    if (!input || !output || capacity == 0) {
        return 0;
    }
    try {
        std::lock_guard<std::mutex> guard(mutex);
        if (!engine) {
            engine = std::make_unique<Calculator>();
            if (user_data) engine->loadExchangeRates();
            engine->loadGlobalDefinitions();
            if (user_data) engine->loadLocalDefinitions();
            for (int id : {FUNCTION_ID_COMMAND, FUNCTION_ID_PLOT, FUNCTION_ID_LOAD, FUNCTION_ID_EXPORT}) {
                if (auto* function = engine->getFunctionById(id)) {
                    function->setActive(false);
                }
            }
        }
        engine->clearMessages();
        EvaluationOptions evaluation = default_user_evaluation_options;
        evaluation.parse_options.dot_as_separator = engine->default_dot_as_separator;
        PrintOptions print = default_print_options;
        print.use_unicode_signs = false;
        print.interval_display = INTERVAL_DISPLAY_SIGNIFICANT_DIGITS;
        auto expression = engine->unlocalizeExpression(input, evaluation.parse_options);
        auto result = engine->calculateAndPrint(expression, 200, evaluation, print);
        bool error = false;
        for (auto* message = engine->message(); message; message = engine->nextMessage()) {
            error |= message->type() == MESSAGE_ERROR;
        }
        if (error || result.empty() || result == expression || result == input || result.size() > capacity) {
            return 0;
        }
        std::memcpy(output, result.data(), result.size());
        return result.size();
    } catch (...) {
        return 0;
    }
}

extern "C" size_t kaze_qalculate_data_dir(char* output, size_t capacity) noexcept {
    if (!output || capacity == 0) {
        return 0;
    }
    try {
        auto path = getLocalDataDir();
        if (path.empty() || path.size() > capacity) return 0;
        std::memcpy(output, path.data(), path.size());
        return path.size();
    } catch (...) {
        return 0;
    }
}

extern "C" void kaze_reset_calculator() noexcept {
    try {
        std::lock_guard<std::mutex> guard(mutex);
        engine.reset();
    } catch (...) {
    }
}
