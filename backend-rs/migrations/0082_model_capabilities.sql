ALTER TABLE model_profiles ADD COLUMN supports_reasoning INTEGER;
ALTER TABLE model_profiles ADD COLUMN efforts TEXT;
ALTER TABLE model_profiles ADD COLUMN supports_tools INTEGER;
ALTER TABLE model_profiles ADD COLUMN images_auto INTEGER NOT NULL DEFAULT 0;
UPDATE model_profiles SET images_auto = 1 WHERE supports_images = 1;
