use super::*;

    #[test]
    fn civil_day_numbers_are_consecutive() {
        assert_eq!(civil_day_number(1970, 1, 1), 0);
        assert_eq!(
            civil_day_number(2027, 1, 1) - civil_day_number(2026, 12, 31),
            1
        );
        assert_eq!(
            civil_day_number(2024, 3, 1) - civil_day_number(2024, 2, 29),
            1
        );
    }

    #[test]
    fn buckets_follow_calendar_days() {
        let today = 1000;
        assert_eq!(bucket_for_day(today, today), DateBucket::Today);
        assert_eq!(bucket_for_day(today + 1, today), DateBucket::Today);
        assert_eq!(bucket_for_day(today - 1, today), DateBucket::Yesterday);
        assert_eq!(bucket_for_day(today - 2, today), DateBucket::Previous7Days);
        assert_eq!(bucket_for_day(today - 7, today), DateBucket::Previous7Days);
        assert_eq!(bucket_for_day(today - 8, today), DateBucket::Previous30Days);
        assert_eq!(
            bucket_for_day(today - 30, today),
            DateBucket::Previous30Days
        );
        assert_eq!(bucket_for_day(today - 31, today), DateBucket::Older);
    }
