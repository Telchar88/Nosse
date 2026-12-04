-- Stan z ostatniej wymiany z bazą partnerską: wersja rekordu (pola w JSON), jaką partner miał
-- przy ostatnim scaleniu. Pozwala odróżnić „zmieniono tylko tu / tylko tam" od konfliktu.
CREATE TABLE sync_state (
    partner_db_id TEXT NOT NULL,
    table_name    TEXT NOT NULL,
    record_id     TEXT NOT NULL,
    snapshot      TEXT NOT NULL,
    PRIMARY KEY (partner_db_id, table_name, record_id)
);
