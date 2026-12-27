ALTER TABLE solves ADD COLUMN htm_move_count INTEGER CHECK (htm_move_count > 0);
ALTER TABLE solves ADD COLUMN htm_stage_counts TEXT;
