#define _POSIX_C_SOURCE 200809L
#include <libical/ical.h>
#include <stdint.h>
#include <time.h>

int64_t kaze_ical_local(int year, int month, int day, int hour, int minute, int second) {
    struct tm t = {.tm_year = year - 1900, .tm_mon = month - 1, .tm_mday = day,
        .tm_hour = hour, .tm_min = minute, .tm_sec = second, .tm_isdst = -1};
    return mktime(&t);
}

struct icaltimetype kaze_ical_from_timet(int64_t when, int is_date, const icaltimezone *zone) {
    return icaltime_from_timet_with_zone(when, is_date != 0, zone);
}

struct icaltimetype kaze_ical_local_bound(int64_t when) {
    time_t instant = when;
    struct tm t;
    struct icaltimetype result = icaltime_null_time();
    if (localtime_r(&instant, &t)) {
        int64_t year = (int64_t)t.tm_year + 1900;
        if (year < 1 || year > 9999) return result;
        result.year = (int)year;
        result.month = t.tm_mon + 1;
        result.day = t.tm_mday;
        result.hour = t.tm_hour;
        result.minute = t.tm_min;
        result.second = t.tm_sec;
    }
    return result;
}

icalrecur_iterator* kaze_ical_recur(icalproperty *property, struct icaltimetype start, struct icaltimetype lower) {
    if (!property) return NULL;
#if ICAL_CHECK_VERSION(4, 0, 0)
    struct icalrecurrencetype *rule = icalproperty_get_rrule(property);
    if (!rule) return NULL;
#else
    struct icalrecurrencetype value = icalproperty_get_rrule(property);
    struct icalrecurrencetype *rule = &value;
#endif
    int count = rule->count;
    icalrecur_iterator *it = NULL;
    if (rule->interval > 0 && rule->freq != ICAL_NO_RECURRENCE &&
        rule->freq != ICAL_SECONDLY_RECURRENCE &&
        (icaltime_is_null_time(rule->until) || icaltime_compare(lower, rule->until) <= 0)) {
#if ICAL_CHECK_VERSION(4, 0, 0)
        it = icalrecur_iterator_new(rule, start);
#else
        it = icalrecur_iterator_new(*rule, start);
#endif
    }
    if (it && !count && icaltime_compare(lower, start) > 0 &&
        !icalrecur_iterator_set_start(it, lower)) {
        icalrecur_iterator_free(it);
        return NULL;
    }
    return it;
}

int kaze_ical_bad_trigger(struct icaltriggertype trigger) {
    return icaltriggertype_is_bad_trigger(trigger);
}

int kaze_ical_excluded(icalcomponent *component, struct icaltimetype *start, struct icaltimetype *occurrence) {
    if (!component || !start || !occurrence) return 0;
    return icalproperty_recurrence_is_excluded(component, start, occurrence);
}
